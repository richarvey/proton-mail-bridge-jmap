// SPDX-License-Identifier: AGPL-3.0-or-later
//! Email/set and Email/import (RFC 8621 §4.6, §4.8).

use std::collections::BTreeSet;

use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address;
use pmbj_store::changes::kind;
use pmbj_store::emails::EmailRow;
use serde_json::{Map, Value, json};

use crate::email_get::keywords;
use crate::email_parts::email_blob_id;
use crate::envelope::Ctx;
use crate::error::{MResult, MethodError, set_error, set_error_props};
use crate::util::{Args, opt_str, parse_state, parse_utc_date, state};

/// Keywords backed by Proton state; everything else is kept locally.
const PROTON_KEYWORDS: &[&str] = &["$seen", "$flagged", "$forwarded", "$draft"];

fn check_state(ctx: &Ctx, args: &Args) -> MResult<i64> {
    let cur = ctx.engine.store().state(&ctx.account_id, kind::EMAIL)?;
    if let Some(s) = opt_str(args, "ifInState")?
        && parse_state(&s) != Some(cur)
    {
        return Err(MethodError::new(
            "stateMismatch",
            "ifInState does not match",
        ));
    }
    Ok(cur)
}

fn bool_map(v: &Value) -> Option<BTreeSet<String>> {
    v.as_object().map(|m| {
        m.iter()
            .filter(|(_, v)| v.as_bool() == Some(true))
            .map(|(k, _)| k.clone())
            .collect()
    })
}

/// Applies a PatchObject to current keywords and mailbox ids.
fn apply_patch(
    ctx: &Ctx,
    row: &EmailRow,
    patch: &Map<String, Value>,
) -> Result<(BTreeSet<String>, BTreeSet<String>), Value> {
    let mut kw: BTreeSet<String> = keywords(row).keys().cloned().collect();
    let mut mb: BTreeSet<String> = row.mailbox_ids.clone();
    for (path, v) in patch {
        let bad = |p: &str| set_error_props("invalidProperties", format!("cannot patch {p}"), &[p]);
        if path == "keywords" {
            kw = bool_map(v)
                .ok_or_else(|| bad(path))?
                .into_iter()
                .map(|k| k.to_ascii_lowercase())
                .collect();
        } else if path == "mailboxIds" {
            mb = bool_map(v)
                .ok_or_else(|| bad(path))?
                .into_iter()
                .map(|m| ctx.resolve_id(&m))
                .collect();
        } else if let Some(k) = path.strip_prefix("keywords/") {
            match v {
                Value::Bool(true) => kw.insert(k.to_ascii_lowercase()),
                Value::Null | Value::Bool(false) => kw.remove(&k.to_ascii_lowercase()),
                _ => return Err(bad(path)),
            };
        } else if let Some(m) = path.strip_prefix("mailboxIds/") {
            let m = ctx.resolve_id(m);
            match v {
                Value::Bool(true) => mb.insert(m),
                Value::Null | Value::Bool(false) => mb.remove(&m),
                _ => return Err(bad(path)),
            };
        } else {
            return Err(set_error_props(
                "invalidProperties",
                format!("{path} cannot be changed"),
                &[path.as_str()],
            ));
        }
    }
    Ok((kw, mb))
}

/// Applies an update to one email. Returns the properties that differ from
/// what the client asked for (e.g. a folder Proton kept), or a SetError.
pub(crate) async fn update_one(
    ctx: &Ctx,
    row: &EmailRow,
    patch: &Map<String, Value>,
) -> Result<Value, Value> {
    let (kw, mb) = apply_patch(ctx, row, patch)?;
    let acc = ctx
        .engine
        .account(&ctx.account_id)
        .await
        .map_err(|e| set_error("serverFail", e.to_string()))?;
    let fail = |e: pmbj_engine::Error| match e {
        pmbj_engine::Error::Invalid(m) => set_error_props("invalidProperties", m, &["mailboxIds"]),
        other => set_error("serverFail", other.to_string()),
    };
    let flag = |k: &str| Some(kw.contains(k));
    pmbj_engine::write::set_flags(
        &ctx.engine,
        &acc,
        std::slice::from_ref(row),
        flag("$seen"),
        flag("$flagged"),
        flag("$forwarded"),
    )
    .await
    .map_err(fail)?;
    let local: BTreeSet<String> = kw
        .iter()
        .filter(|k| !PROTON_KEYWORDS.contains(&k.as_str()))
        .filter(|k| !(k.as_str() == "$answered" && row.replied))
        .cloned()
        .collect();
    ctx.engine
        .store()
        .set_local_keywords(&ctx.account_id, &row.id, &local)
        .map_err(|e| set_error("serverFail", e.to_string()))?;
    if mb != row.mailbox_ids {
        let fresh = ctx
            .engine
            .store()
            .email(&ctx.account_id, &row.id)
            .ok()
            .flatten()
            .unwrap_or_else(|| row.clone());
        pmbj_engine::write::set_mailboxes(&ctx.engine, &acc, &fresh, &mb)
            .await
            .map_err(fail)?;
    }
    let after = ctx
        .engine
        .store()
        .email(&ctx.account_id, &row.id)
        .ok()
        .flatten();
    match after {
        Some(a) if a.mailbox_ids != mb => Ok(
            json!({ "mailboxIds": a.mailbox_ids.iter().map(|m| (m.clone(), Value::Bool(true))).collect::<Map<_, _>>() }),
        ),
        _ => Ok(Value::Null),
    }
}

fn addr_list(v: Option<&Value>) -> Option<Address<'static>> {
    let items: Vec<Address<'static>> = v?
        .as_array()?
        .iter()
        .filter_map(|a| {
            let email = a.get("email")?.as_str()?.to_owned();
            let name = a.get("name").and_then(Value::as_str).map(str::to_owned);
            Some(Address::new_address(name, email))
        })
        .collect();
    (!items.is_empty()).then(|| Address::from(items))
}

/// Builds RFC 5322 from a JMAP Email create object (textBody/htmlBody/attachments form).
async fn build_raw(ctx: &Ctx, obj: &Map<String, Value>) -> Result<Vec<u8>, Value> {
    if obj.contains_key("bodyStructure") {
        return Err(set_error_props(
            "invalidProperties",
            "bodyStructure is not supported; use textBody/htmlBody/attachments",
            &["bodyStructure"],
        ));
    }
    let mut b = MessageBuilder::new();
    if let Some(a) = addr_list(obj.get("from")) {
        b = b.from(a);
    }
    if let Some(a) = addr_list(obj.get("to")) {
        b = b.to(a);
    }
    if let Some(a) = addr_list(obj.get("cc")) {
        b = b.cc(a);
    }
    if let Some(a) = addr_list(obj.get("bcc")) {
        b = b.bcc(a);
    }
    if let Some(a) = addr_list(obj.get("replyTo")) {
        b = b.reply_to(a);
    }
    if let Some(s) = obj.get("subject").and_then(Value::as_str) {
        b = b.subject(s.to_owned());
    }
    let date = obj
        .get("sentAt")
        .and_then(Value::as_str)
        .and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok())
        .map_or_else(|| chrono::Utc::now().timestamp(), |d| d.timestamp());
    b = b.date(date);
    let ids = |k: &str| {
        obj.get(k).and_then(Value::as_array).map(|v| {
            v.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        })
    };
    if let Some(m) = ids("messageId").and_then(|v| v.into_iter().next()) {
        b = b.message_id(m);
    }
    if let Some(v) = ids("inReplyTo").filter(|v| !v.is_empty()) {
        b = b.in_reply_to(v);
    }
    if let Some(v) = ids("references").filter(|v| !v.is_empty()) {
        b = b.references(v);
    }
    let values = obj
        .get("bodyValues")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let body_of = |k: &str| -> Option<String> {
        let part = obj.get(k)?.as_array()?.first()?;
        let pid = part.get("partId")?.as_str()?;
        values.get(pid)?.get("value")?.as_str().map(str::to_owned)
    };
    if let Some(t) = body_of("textBody") {
        b = b.text_body(t);
    }
    if let Some(h) = body_of("htmlBody") {
        b = b.html_body(h);
    }
    if let Some(atts) = obj.get("attachments").and_then(Value::as_array) {
        for a in atts {
            let blob = a.get("blobId").and_then(Value::as_str).ok_or_else(|| {
                set_error_props(
                    "invalidProperties",
                    "attachment needs blobId",
                    &["attachments"],
                )
            })?;
            let blob = ctx.resolve_id(blob);
            let (data, detected) = crate::blob::download(&ctx.engine, &ctx.account_id, &blob)
                .await
                .ok()
                .flatten()
                .ok_or_else(|| set_error("blobNotFound", format!("blob {blob} not found")))?;
            let ty = a
                .get("type")
                .and_then(Value::as_str)
                .map_or(detected, str::to_owned);
            let name = a
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("attachment")
                .to_owned();
            match (
                a.get("disposition").and_then(Value::as_str),
                a.get("cid").and_then(Value::as_str),
            ) {
                (Some("inline"), Some(cid)) => b = b.inline(ty, cid.to_owned(), data),
                _ => b = b.attachment(ty, name, data),
            }
        }
    }
    b.write_to_vec()
        .map_err(|e| set_error("serverFail", e.to_string()))
}

/// Creates an email from raw bytes: a Proton draft if it targets Drafts or has
/// `$draft`, otherwise an import.
async fn create_from_raw(
    ctx: &Ctx,
    raw: &[u8],
    mailbox_ids: &BTreeSet<String>,
    kw: &BTreeSet<String>,
) -> Result<Value, Value> {
    let acc = ctx
        .engine
        .account(&ctx.account_id)
        .await
        .map_err(|e| set_error("serverFail", e.to_string()))?;
    let all = ctx
        .engine
        .store()
        .mailboxes(&ctx.account_id)
        .map_err(|e| set_error("serverFail", e.to_string()))?;
    if mailbox_ids.is_empty() || mailbox_ids.iter().any(|m| !all.iter().any(|x| &x.id == m)) {
        return Err(set_error_props(
            "invalidProperties",
            "mailboxIds must name existing mailboxes",
            &["mailboxIds"],
        ));
    }
    let drafts = all
        .iter()
        .find(|m| m.role.as_deref() == Some("drafts"))
        .map(|m| m.id.clone());
    let is_draft =
        kw.contains("$draft") || drafts.as_ref().is_some_and(|d| mailbox_ids.contains(d));
    let res = if is_draft {
        pmbj_engine::compose::create_draft(&ctx.engine, &acc, raw).await
    } else {
        pmbj_engine::compose::import(&ctx.engine, &acc, raw, mailbox_ids, kw.contains("$seen"))
            .await
    };
    let row = res.map_err(|e| match e {
        pmbj_engine::Error::Invalid(m) => set_error("invalidEmail", m),
        other => set_error("serverFail", other.to_string()),
    })?;
    let local: BTreeSet<String> = kw
        .iter()
        .filter(|k| !PROTON_KEYWORDS.contains(&k.as_str()))
        .cloned()
        .collect();
    if !local.is_empty() {
        let _ = ctx
            .engine
            .store()
            .set_local_keywords(&ctx.account_id, &row.id, &local);
    }
    if !is_draft && kw.contains("$seen") == row.unread {
        let _ = pmbj_engine::write::set_flags(
            &ctx.engine,
            &acc,
            std::slice::from_ref(&row),
            Some(kw.contains("$seen")),
            None,
            None,
        )
        .await;
    }
    Ok(
        json!({ "id": row.id, "blobId": email_blob_id(&row.id), "threadId": row.thread_id, "size": raw.len() }),
    )
}

pub async fn set(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let old = check_state(ctx, &args)?;
    let store = ctx.engine.store().clone();
    let total = ["create", "update"]
        .iter()
        .filter_map(|k| args.get(*k)?.as_object().map(Map::len))
        .sum::<usize>()
        + args
            .get("destroy")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
    if total > ctx.limits.max_objects_in_set {
        return Err(MethodError::new(
            "requestTooLarge",
            "too many objects in one /set",
        ));
    }
    let (mut created, mut not_created) = (Map::new(), Map::new());
    if let Some(create) = args.get("create").and_then(Value::as_object) {
        for (cid, obj) in create {
            let Some(obj) = obj.as_object() else {
                not_created.insert(cid.clone(), set_error("invalidProperties", "not an object"));
                continue;
            };
            let mb: BTreeSet<String> = obj
                .get("mailboxIds")
                .and_then(bool_map)
                .unwrap_or_default()
                .iter()
                .map(|m| ctx.resolve_id(m))
                .collect();
            let kw: BTreeSet<String> = obj
                .get("keywords")
                .and_then(bool_map)
                .unwrap_or_default()
                .into_iter()
                .map(|k| k.to_ascii_lowercase())
                .collect();
            let res = match build_raw(ctx, obj).await {
                Ok(raw) => create_from_raw(ctx, &raw, &mb, &kw).await,
                Err(e) => Err(e),
            };
            match res {
                Ok(v) => {
                    if let Some(id) = v.get("id").and_then(Value::as_str) {
                        ctx.created_ids.insert(cid.clone(), id.to_owned());
                    }
                    created.insert(cid.clone(), v);
                }
                Err(e) => {
                    not_created.insert(cid.clone(), e);
                }
            }
        }
    }
    let (mut updated, mut not_updated) = (Map::new(), Map::new());
    if let Some(update) = args.get("update").and_then(Value::as_object) {
        // Fast path: identical patches that only touch Proton-backed keywords
        // (e.g. "mark 500 messages read") become one bulk call per group.
        let mut groups: std::collections::BTreeMap<String, Vec<EmailRow>> =
            std::collections::BTreeMap::new();
        let mut rest: Vec<(String, &Value)> = Vec::new();
        for (id, patch) in update {
            let id = ctx.resolve_id(id);
            let simple = patch.as_object().is_some_and(|p| {
                !p.is_empty()
                    && p.iter().all(|(k, v)| {
                        k.strip_prefix("keywords/").is_some_and(|kw| {
                            ["$seen", "$flagged", "$forwarded"]
                                .contains(&kw.to_ascii_lowercase().as_str())
                        }) && (v.is_null() || v.is_boolean())
                    })
            });
            match (simple, store.email(&ctx.account_id, &id)?) {
                (true, Some(row)) => groups.entry(patch.to_string()).or_default().push(row),
                _ => rest.push((id, patch)),
            }
        }
        if !groups.is_empty() {
            let acc = ctx.engine.account(&ctx.account_id).await?;
            for (patch, rows) in groups {
                let p: Map<String, Value> = serde_json::from_str(&patch).unwrap_or_default();
                let get = |k: &str| {
                    p.iter()
                        .find(|(pk, _)| pk.eq_ignore_ascii_case(&format!("keywords/{k}")))
                        .map(|(_, v)| v.as_bool() == Some(true))
                };
                match pmbj_engine::write::set_flags(
                    &ctx.engine,
                    &acc,
                    &rows,
                    get("$seen"),
                    get("$flagged"),
                    get("$forwarded"),
                )
                .await
                {
                    Ok(()) => rows.iter().for_each(|r| {
                        updated.insert(r.id.clone(), Value::Null);
                    }),
                    Err(e) => rows.iter().for_each(|r| {
                        not_updated.insert(r.id.clone(), set_error("serverFail", e.to_string()));
                    }),
                }
            }
        }
        for (id, patch) in rest {
            let Some(patch) = patch.as_object() else {
                not_updated.insert(id, set_error("invalidPatch", "patch must be an object"));
                continue;
            };
            match store.email(&ctx.account_id, &id)? {
                None => {
                    not_updated.insert(id, set_error("notFound", "no such email"));
                }
                Some(row) => match update_one(ctx, &row, patch).await {
                    Ok(v) => {
                        updated.insert(id, v);
                    }
                    Err(e) => {
                        not_updated.insert(id, e);
                    }
                },
            }
        }
    }
    let (mut destroyed, mut not_destroyed) = (Vec::new(), Map::new());
    if let Some(list) = args.get("destroy").and_then(Value::as_array) {
        let mut rows = Vec::new();
        for id in list.iter().filter_map(Value::as_str) {
            let id = ctx.resolve_id(id);
            match store.email(&ctx.account_id, &id)? {
                Some(r) => rows.push(r),
                None => {
                    not_destroyed.insert(id, set_error("notFound", "no such email"));
                }
            }
        }
        if !rows.is_empty() {
            let acc = ctx.engine.account(&ctx.account_id).await?;
            match pmbj_engine::write::destroy(&ctx.engine, &acc, &rows).await {
                Ok(()) => destroyed.extend(rows.into_iter().map(|r| r.id)),
                Err(e) => {
                    for r in rows {
                        not_destroyed.insert(r.id, set_error("serverFail", e.to_string()));
                    }
                }
            }
        }
    }
    let new = store.state(&ctx.account_id, kind::EMAIL)?;
    let opt = |m: Map<String, Value>| {
        if m.is_empty() {
            Value::Null
        } else {
            Value::Object(m)
        }
    };
    Ok(json!({
        "accountId": ctx.account_id, "oldState": state(old), "newState": state(new),
        "created": opt(created), "updated": opt(updated),
        "destroyed": if destroyed.is_empty() { Value::Null } else { json!(destroyed) },
        "notCreated": opt(not_created), "notUpdated": opt(not_updated), "notDestroyed": opt(not_destroyed),
    }))
}

pub async fn import(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let old = check_state(ctx, &args)?;
    let emails = args
        .get("emails")
        .and_then(Value::as_object)
        .ok_or_else(|| MethodError::invalid_arguments("emails is required"))?;
    let (mut created, mut not_created) = (Map::new(), Map::new());
    for (cid, obj) in emails {
        let blob = obj
            .get("blobId")
            .and_then(Value::as_str)
            .map(|b| ctx.resolve_id(b));
        let data = match blob {
            Some(b) => crate::blob::download(&ctx.engine, &ctx.account_id, &b)
                .await
                .ok()
                .flatten(),
            None => None,
        };
        let Some((raw, _)) = data else {
            not_created.insert(cid.clone(), set_error("blobNotFound", "blobId not found"));
            continue;
        };
        let mb: BTreeSet<String> = obj
            .get("mailboxIds")
            .and_then(bool_map)
            .unwrap_or_default()
            .iter()
            .map(|m| ctx.resolve_id(m))
            .collect();
        let kw: BTreeSet<String> = obj
            .get("keywords")
            .and_then(bool_map)
            .unwrap_or_default()
            .into_iter()
            .map(|k| k.to_ascii_lowercase())
            .collect();
        if let Some(r) = obj.get("receivedAt").and_then(Value::as_str)
            && parse_utc_date(r).is_err()
        {
            not_created.insert(
                cid.clone(),
                set_error_props("invalidProperties", "bad receivedAt", &["receivedAt"]),
            );
            continue;
        }
        match create_from_raw(ctx, &raw, &mb, &kw).await {
            Ok(v) => {
                if let Some(id) = v.get("id").and_then(Value::as_str) {
                    ctx.created_ids.insert(cid.clone(), id.to_owned());
                }
                created.insert(cid.clone(), v);
            }
            Err(e) => {
                not_created.insert(cid.clone(), e);
            }
        }
    }
    let new = ctx.engine.store().state(&ctx.account_id, kind::EMAIL)?;
    let opt = |m: Map<String, Value>| {
        if m.is_empty() {
            Value::Null
        } else {
            Value::Object(m)
        }
    };
    Ok(
        json!({ "accountId": ctx.account_id, "oldState": state(old), "newState": state(new), "created": opt(created), "notCreated": opt(not_created) }),
    )
}
