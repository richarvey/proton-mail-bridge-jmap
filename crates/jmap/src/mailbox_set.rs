// SPDX-License-Identifier: AGPL-3.0-or-later
//! Mailbox/set (RFC 8621 §2.5): user folders and labels.
//!
//! A new top-level mailbox becomes a Proton **label** unless the client sets the
//! private property `isFolder: true` (or gives a parent, since only folders
//! nest). System mailboxes cannot be changed.

use pmbj_store::changes::kind;
use pmbj_store::mailboxes::MailboxRow;
use serde_json::{Map, Value, json};

use crate::envelope::Ctx;
use crate::error::{MResult, MethodError, set_error, set_error_props};
use crate::util::{Args, opt_bool, opt_str, parse_state, state};

const MAX_NAME: usize = 100;

fn engine_err(e: pmbj_engine::Error) -> Value {
    match e {
        pmbj_engine::Error::Invalid(m) => set_error("forbidden", m),
        pmbj_engine::Error::Proton(p) => set_error("invalidProperties", p.to_string()),
        other => set_error("serverFail", other.to_string()),
    }
}

fn name_of(obj: &Map<String, Value>) -> Result<Option<String>, Value> {
    match obj.get("name") {
        None => Ok(None),
        Some(Value::String(n)) if !n.trim().is_empty() && n.chars().count() <= MAX_NAME => {
            Ok(Some(n.trim().to_owned()))
        }
        _ => Err(set_error_props(
            "invalidProperties",
            "name must be 1-100 characters",
            &["name"],
        )),
    }
}

fn parent_of(
    ctx: &Ctx,
    all: &[MailboxRow],
    obj: &Map<String, Value>,
) -> Result<Option<Option<MailboxRow>>, Value> {
    match obj.get("parentId") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(p)) => {
            let p = ctx.resolve_id(p);
            all.iter()
                .find(|m| m.id == p)
                .cloned()
                .map(|m| Some(Some(m)))
                .ok_or_else(|| {
                    set_error_props("invalidProperties", "parentId not found", &["parentId"])
                })
        }
        _ => Err(set_error_props(
            "invalidProperties",
            "bad parentId",
            &["parentId"],
        )),
    }
}

pub async fn set(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let store = ctx.engine.store().clone();
    let old = store.state(&ctx.account_id, kind::MAILBOX)?;
    if let Some(s) = opt_str(&args, "ifInState")?
        && parse_state(&s) != Some(old)
    {
        return Err(MethodError::new(
            "stateMismatch",
            "ifInState does not match",
        ));
    }
    let remove_emails = opt_bool(&args, "onDestroyRemoveEmails", false)?;
    let acc = ctx.engine.account(&ctx.account_id).await?;
    let (mut created, mut not_created, mut updated, mut not_updated) =
        (Map::new(), Map::new(), Map::new(), Map::new());
    let (mut destroyed, mut not_destroyed) = (Vec::new(), Map::new());

    if let Some(create) = args.get("create").and_then(Value::as_object) {
        for (cid, obj) in create {
            let all = store.mailboxes(&ctx.account_id)?;
            let Some(obj) = obj.as_object() else { continue };
            let res: Result<String, Value> = async {
                if obj.get("role").is_some_and(|r| !r.is_null()) {
                    return Err(set_error_props(
                        "invalidProperties",
                        "roles are fixed by Proton",
                        &["role"],
                    ));
                }
                let name = name_of(obj)?.ok_or_else(|| {
                    set_error_props("invalidProperties", "name is required", &["name"])
                })?;
                let parent = parent_of(ctx, &all, obj)?.flatten();
                let folder = obj
                    .get("isFolder")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                pmbj_engine::write::create_mailbox(
                    &ctx.engine,
                    &acc,
                    &name,
                    parent.as_ref(),
                    folder,
                )
                .await
                .map_err(engine_err)
            }
            .await;
            match res {
                Ok(id) => {
                    ctx.created_ids.insert(cid.clone(), id.clone());
                    created.insert(
                        cid.clone(),
                        json!({ "id": id, "isSubscribed": true, "sortOrder": 0 }),
                    );
                }
                Err(e) => {
                    not_created.insert(cid.clone(), e);
                }
            }
        }
    }
    if let Some(update) = args.get("update").and_then(Value::as_object) {
        for (id, patch) in update {
            let id = ctx.resolve_id(id);
            let all = store.mailboxes(&ctx.account_id)?;
            let res: Result<(), Value> = async {
                let mb = all
                    .iter()
                    .find(|m| m.id == id)
                    .ok_or_else(|| set_error("notFound", "no such mailbox"))?;
                let patch = patch
                    .as_object()
                    .ok_or_else(|| set_error("invalidPatch", "not an object"))?;
                for k in patch.keys() {
                    if !["name", "parentId", "sortOrder", "isSubscribed"].contains(&k.as_str()) {
                        return Err(set_error_props(
                            "invalidProperties",
                            format!("{k} cannot be changed"),
                            &[k.as_str()],
                        ));
                    }
                }
                let name = name_of(patch)?;
                let parent = parent_of(ctx, &all, patch)?;
                if name.is_none() && parent.is_none() {
                    return Ok(());
                }
                let parent = parent.unwrap_or_else(|| {
                    mb.parent_id
                        .as_ref()
                        .and_then(|p| all.iter().find(|m| &m.id == p).cloned())
                });
                if parent.as_ref().is_some_and(|p| p.id == mb.id) {
                    return Err(set_error_props(
                        "invalidProperties",
                        "a mailbox cannot be its own parent",
                        &["parentId"],
                    ));
                }
                let name = name.unwrap_or_else(|| mb.name.clone());
                pmbj_engine::write::update_mailbox(&ctx.engine, &acc, mb, &name, parent.as_ref())
                    .await
                    .map_err(engine_err)
            }
            .await;
            match res {
                Ok(()) => {
                    updated.insert(id, Value::Null);
                }
                Err(e) => {
                    not_updated.insert(id, e);
                }
            }
        }
    }
    if let Some(list) = args.get("destroy").and_then(Value::as_array) {
        for id in list.iter().filter_map(Value::as_str) {
            let id = ctx.resolve_id(id);
            let all = store.mailboxes(&ctx.account_id)?;
            let counts = store.mailbox_counts(&ctx.account_id)?;
            let res: Result<(), Value> = async {
                let mb = all
                    .iter()
                    .find(|m| m.id == id)
                    .ok_or_else(|| set_error("notFound", "no such mailbox"))?;
                if all
                    .iter()
                    .any(|m| m.parent_id.as_deref() == Some(id.as_str()))
                {
                    return Err(set_error(
                        "mailboxHasChild",
                        "delete or move the child mailboxes first",
                    ));
                }
                let n = counts.get(&id).map_or(0, |c| c.total_emails);
                if n > 0 && !remove_emails {
                    return Err(set_error(
                        "mailboxHasEmail",
                        "the mailbox is not empty (set onDestroyRemoveEmails)",
                    ));
                }
                pmbj_engine::write::delete_mailbox(&ctx.engine, &acc, mb)
                    .await
                    .map_err(engine_err)
            }
            .await;
            match res {
                Ok(()) => destroyed.push(id),
                Err(e) => {
                    not_destroyed.insert(id, e);
                }
            }
        }
    }
    let new = store.state(&ctx.account_id, kind::MAILBOX)?;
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
