// SPDX-License-Identifier: AGPL-3.0-or-later
//! EmailSubmission/get, /query and /set (RFC 8621 §7).

use pmbj_store::changes::kind;
use pmbj_store::submissions::SubmissionRow;
use serde_json::{Map, Value, json};

use crate::envelope::Ctx;
use crate::error::{MResult, MethodError, set_error, set_error_props};
use crate::util::{Args, opt_str_list, pick, state, utc_date};

fn to_json(s: &SubmissionRow) -> Map<String, Value> {
    let envelope: Value = serde_json::from_str(&s.envelope).unwrap_or(Value::Null);
    let rcpts: Vec<Value> = envelope["rcptTo"].as_array().cloned().unwrap_or_default();
    let status: Map<String, Value> = rcpts
        .iter()
        .filter_map(|r| r["email"].as_str())
        .map(|e| (e.to_owned(), json!({ "smtpReply": "250 2.0.0 accepted by Proton", "delivered": "unknown", "displayed": "unknown" })))
        .collect();
    let mut o = Map::new();
    o.insert("id".into(), json!(s.id));
    o.insert("identityId".into(), json!(s.identity_id));
    o.insert("emailId".into(), json!(s.email_id));
    o.insert("threadId".into(), json!(s.thread_id));
    o.insert("envelope".into(), envelope);
    o.insert("sendAt".into(), json!(utc_date(s.send_at)));
    o.insert("undoStatus".into(), json!(s.undo_status));
    o.insert("deliveryStatus".into(), Value::Object(status));
    o.insert("dsnBlobIds".into(), json!([]));
    o.insert("mdnBlobIds".into(), json!([]));
    o
}

pub fn get(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let store = ctx.engine.store();
    let st = store.state(&ctx.account_id, kind::SUBMISSION)?;
    let props = opt_str_list(&args, "properties")?;
    let all = store.submissions(&ctx.account_id)?;
    let ids = opt_str_list(&args, "ids")?;
    let mut list = Vec::new();
    let mut not_found = Vec::new();
    match ids {
        None => list.extend(all.iter().map(|s| pick(to_json(s), props.as_deref()))),
        Some(ids) => {
            for id in ids {
                let id = ctx.resolve_id(&id);
                match all.iter().find(|s| s.id == id) {
                    Some(s) => list.push(pick(to_json(s), props.as_deref())),
                    None => not_found.push(id),
                }
            }
        }
    }
    Ok(
        json!({ "accountId": ctx.account_id, "state": state(st), "list": list, "notFound": not_found }),
    )
}

pub fn query(ctx: &mut Ctx, _args: Args) -> MResult<Value> {
    let st = ctx
        .engine
        .store()
        .state(&ctx.account_id, kind::SUBMISSION)?;
    let ids: Vec<String> = ctx
        .engine
        .store()
        .submissions(&ctx.account_id)?
        .into_iter()
        .map(|s| s.id)
        .collect();
    Ok(
        json!({ "accountId": ctx.account_id, "queryState": state(st), "canCalculateChanges": false, "position": 0, "ids": ids, "total": ids.len() }),
    )
}

async fn create_one(ctx: &Ctx, obj: &Map<String, Value>) -> Result<SubmissionRow, Value> {
    let store = ctx.engine.store();
    let identity_id = obj
        .get("identityId")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            set_error_props(
                "invalidProperties",
                "identityId is required",
                &["identityId"],
            )
        })?;
    let email_id = obj
        .get("emailId")
        .and_then(Value::as_str)
        .map(|e| ctx.resolve_id(e))
        .ok_or_else(|| set_error_props("invalidProperties", "emailId is required", &["emailId"]))?;
    let identity = store
        .identities(&ctx.account_id)
        .map_err(|e| set_error("serverFail", e.to_string()))?
        .into_iter()
        .find(|i| i.id == identity_id)
        .ok_or_else(|| {
            set_error_props("invalidProperties", "unknown identityId", &["identityId"])
        })?;
    let email = store
        .email(&ctx.account_id, &email_id)
        .map_err(|e| set_error("serverFail", e.to_string()))?
        .ok_or_else(|| set_error("invalidEmail", "emailId not found"))?;
    let rcpt: Vec<String> = obj
        .get("envelope")
        .and_then(|e| e.get("rcptTo"))
        .and_then(Value::as_array)
        .map(|v| {
            v.iter()
                .filter_map(|r| r.get("email")?.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let acc = ctx
        .engine
        .account(&ctx.account_id)
        .await
        .map_err(|e| set_error("serverFail", e.to_string()))?;
    let sent = pmbj_engine::send::send(&ctx.engine, &acc, &email, &identity.proton_id, &rcpt)
        .await
        .map_err(|e| match e {
            pmbj_engine::Error::Invalid(m)
                if m.contains("not in the message") || m.contains("does not exist") =>
            {
                set_error("invalidRecipients", m)
            }
            pmbj_engine::Error::Invalid(m) => set_error("forbiddenToSend", m),
            pmbj_engine::Error::Proton(pmbj_proton::Error::Api {
                code: 2024,
                message,
                ..
            }) => set_error("tooLarge", message),
            other => set_error("serverFail", other.to_string()),
        })?;
    let sent_row = store
        .email_by_proton(&ctx.account_id, &sent.proton_id)
        .ok()
        .flatten();
    let (final_email, thread) = sent_row.map_or((email.id.clone(), email.thread_id.clone()), |r| {
        (r.id, r.thread_id)
    });
    let envelope = obj
        .get("envelope")
        .cloned()
        .unwrap_or_else(|| json!({ "mailFrom": { "email": identity.email }, "rcptTo": [] }));
    store
        .add_submission(
            &ctx.account_id,
            &identity.id,
            &final_email,
            &thread,
            &envelope.to_string(),
            &sent.proton_id,
        )
        .map_err(|e| set_error("serverFail", e.to_string()))
}

pub async fn set(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let store = ctx.engine.store().clone();
    let old = store.state(&ctx.account_id, kind::SUBMISSION)?;
    let (mut created, mut not_created) = (Map::new(), Map::new());
    let mut done: Vec<(String, SubmissionRow)> = Vec::new();
    if let Some(create) = args.get("create").and_then(Value::as_object) {
        for (cid, obj) in create {
            let Some(obj) = obj.as_object() else { continue };
            match create_one(ctx, obj).await {
                Ok(s) => {
                    ctx.created_ids.insert(cid.clone(), s.id.clone());
                    created.insert(cid.clone(), json!({ "id": s.id, "sendAt": utc_date(s.send_at), "undoStatus": "final", "threadId": s.thread_id }));
                    done.push((cid.clone(), s));
                }
                Err(e) => {
                    not_created.insert(cid.clone(), e);
                }
            }
        }
    }
    let mut not_updated = Map::new();
    if let Some(update) = args.get("update").and_then(Value::as_object) {
        for id in update.keys() {
            not_updated.insert(
                id.clone(),
                set_error("cannotUnsend", "sends are final once Proton accepts them"),
            );
        }
    }
    let mut not_destroyed = Map::new();
    if let Some(list) = args.get("destroy").and_then(Value::as_array) {
        for id in list.iter().filter_map(Value::as_str) {
            not_destroyed.insert(
                id.to_owned(),
                set_error("forbidden", "submissions are kept as a record"),
            );
        }
    }
    let new = store.state(&ctx.account_id, kind::SUBMISSION)?;
    let opt = |m: Map<String, Value>| {
        if m.is_empty() {
            Value::Null
        } else {
            Value::Object(m)
        }
    };
    let response = json!({
        "accountId": ctx.account_id, "oldState": state(old), "newState": state(new),
        "created": opt(created), "updated": null, "destroyed": null,
        "notCreated": opt(not_created), "notUpdated": opt(not_updated), "notDestroyed": opt(not_destroyed),
    });

    // Implicit Email/set for onSuccessUpdateEmail / onSuccessDestroyEmail (§7.5).
    let on_update = args.get("onSuccessUpdateEmail").and_then(Value::as_object);
    let on_destroy = args.get("onSuccessDestroyEmail").and_then(Value::as_array);
    if !done.is_empty() && (on_update.is_some() || on_destroy.is_some()) {
        let email_old = store.state(&ctx.account_id, kind::EMAIL)?;
        let (mut updated, mut not_upd, mut destroyed) = (Map::new(), Map::new(), Vec::new());
        for (cid, sub) in &done {
            let keys = [format!("#{cid}"), sub.id.clone()];
            if let Some(patch) = on_update
                .and_then(|m| keys.iter().find_map(|k| m.get(k)))
                .and_then(Value::as_object)
                && let Ok(Some(row)) = store.email(&ctx.account_id, &sub.email_id)
            {
                match crate::email_set::update_one(ctx, &row, patch).await {
                    Ok(v) => {
                        updated.insert(row.id.clone(), v);
                    }
                    Err(e) => {
                        not_upd.insert(row.id.clone(), e);
                    }
                }
            }
            if on_destroy.is_some_and(|l| {
                l.iter()
                    .filter_map(Value::as_str)
                    .any(|k| keys.iter().any(|x| x == k))
            }) && let Ok(Some(row)) = store.email(&ctx.account_id, &sub.email_id)
                && let Ok(acc) = ctx.engine.account(&ctx.account_id).await
                && pmbj_engine::write::destroy(&ctx.engine, &acc, std::slice::from_ref(&row))
                    .await
                    .is_ok()
            {
                destroyed.push(row.id.clone());
            }
        }
        let email_new = store.state(&ctx.account_id, kind::EMAIL)?;
        ctx.extra.push((
            "Email/set".to_owned(),
            json!({
                "accountId": ctx.account_id, "oldState": state(email_old), "newState": state(email_new),
                "updated": opt(updated), "notUpdated": opt(not_upd),
                "destroyed": if destroyed.is_empty() { Value::Null } else { json!(destroyed) },
            }),
        ));
    }
    if args.get("create").is_none() && args.get("update").is_none() && args.get("destroy").is_none()
    {
        return Err(MethodError::invalid_arguments("nothing to do"));
    }
    Ok(response)
}
