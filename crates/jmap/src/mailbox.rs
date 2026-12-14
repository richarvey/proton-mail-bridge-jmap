// SPDX-License-Identifier: AGPL-3.0-or-later
//! Mailbox/get and Mailbox/query (RFC 8621 §2).

use pmbj_store::changes::kind;
use pmbj_store::mailboxes::{MailboxCounts, MailboxRow};
use serde_json::{Map, Value, json};

use crate::envelope::Ctx;
use crate::error::{MResult, MethodError};
use crate::util::{Args, opt_bool, opt_str_list, pick, state};

fn rights(m: &MailboxRow) -> Value {
    let all_mail = m.proton_id == "5";
    let scheduled = m.proton_id == "12";
    let system = m.kind == "system";
    json!({
        "mayReadItems": true,
        "mayAddItems": !all_mail && !scheduled,
        "mayRemoveItems": !all_mail && !scheduled,
        "maySetSeen": true,
        "maySetKeywords": true,
        "mayCreateChild": m.kind == "folder",
        "mayRename": !system,
        "mayDelete": !system,
        "maySubmit": false
    })
}

pub(crate) fn to_json(m: &MailboxRow, c: MailboxCounts) -> Map<String, Value> {
    let mut o = Map::new();
    o.insert("id".into(), json!(m.id));
    o.insert("name".into(), json!(m.name));
    o.insert("parentId".into(), json!(m.parent_id));
    o.insert("role".into(), json!(m.role));
    o.insert("sortOrder".into(), json!(m.sort_order));
    o.insert("totalEmails".into(), json!(c.total_emails));
    o.insert("unreadEmails".into(), json!(c.unread_emails));
    o.insert("totalThreads".into(), json!(c.total_threads));
    o.insert("unreadThreads".into(), json!(c.unread_threads));
    o.insert("myRights".into(), rights(m));
    o.insert("isSubscribed".into(), json!(true));
    o
}

pub fn get(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let store = ctx.engine.store();
    let st = store.state(&ctx.account_id, kind::MAILBOX)?;
    let props = opt_str_list(&args, "properties")?;
    let ids = opt_str_list(&args, "ids")?
        .map(|v| v.iter().map(|i| ctx.resolve_id(i)).collect::<Vec<_>>());
    if ids
        .as_ref()
        .is_some_and(|v| v.len() > ctx.limits.max_objects_in_get)
    {
        return Err(MethodError::new("requestTooLarge", "too many ids"));
    }
    let all = store.mailboxes(&ctx.account_id)?;
    let counts = store.mailbox_counts(&ctx.account_id)?;
    let mut list = Vec::new();
    let mut not_found = Vec::new();
    match ids {
        None => {
            for m in &all {
                list.push(pick(
                    to_json(m, counts.get(&m.id).copied().unwrap_or_default()),
                    props.as_deref(),
                ));
            }
        }
        Some(ids) => {
            for id in ids {
                match all.iter().find(|m| m.id == id) {
                    Some(m) => list.push(pick(
                        to_json(m, counts.get(&m.id).copied().unwrap_or_default()),
                        props.as_deref(),
                    )),
                    None => not_found.push(id),
                }
            }
        }
    }
    Ok(
        json!({ "accountId": ctx.account_id, "state": state(st), "list": list, "notFound": not_found }),
    )
}

pub fn query(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let store = ctx.engine.store();
    let mut all = store.mailboxes(&ctx.account_id)?;
    if let Some(f) = args.get("filter").filter(|f| !f.is_null()) {
        let f = f
            .as_object()
            .ok_or_else(|| MethodError::invalid_arguments("filter must be an object"))?;
        for (k, v) in f {
            match k.as_str() {
                "parentId" => {
                    let p = v.as_str().map(str::to_owned);
                    all.retain(|m| m.parent_id == p);
                }
                "name" => {
                    let n = v.as_str().unwrap_or("").to_lowercase();
                    all.retain(|m| m.name.to_lowercase().contains(&n));
                }
                "role" => {
                    let r = v.as_str().map(str::to_owned);
                    all.retain(|m| m.role == r);
                }
                "hasAnyRole" => {
                    let want = v.as_bool().unwrap_or(false);
                    all.retain(|m| m.role.is_some() == want);
                }
                "isSubscribed" => {
                    if v.as_bool() == Some(false) {
                        all.clear();
                    }
                }
                other => {
                    return Err(MethodError::unsupported_filter(format!(
                        "unsupported filter {other}"
                    )));
                }
            }
        }
    }
    let tree = opt_bool(&args, "sortAsTree", false)?;
    if let Some(sort) = args.get("sort").and_then(Value::as_array) {
        for s in sort.iter().rev() {
            let prop = s.get("property").and_then(Value::as_str).unwrap_or("");
            let asc = s
                .get("isAscending")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            match prop {
                "sortOrder" => all.sort_by_key(|m| m.sort_order),
                "name" => all.sort_by_key(|m| m.name.to_lowercase()),
                other => {
                    return Err(MethodError::unsupported_sort(format!(
                        "unsupported sort {other}"
                    )));
                }
            }
            if !asc {
                all.reverse();
            }
        }
    }
    if tree {
        let mut ordered = Vec::new();
        fn walk(parent: Option<&str>, all: &[MailboxRow], out: &mut Vec<String>) {
            for m in all.iter().filter(|m| m.parent_id.as_deref() == parent) {
                out.push(m.id.clone());
                walk(Some(&m.id), all, out);
            }
        }
        walk(None, &all, &mut ordered);
        let ids: Vec<String> = ordered;
        return page(ctx, &args, ids);
    }
    let ids = all.into_iter().map(|m| m.id).collect();
    page(ctx, &args, ids)
}

fn page(ctx: &Ctx, args: &Args, ids: Vec<String>) -> MResult<Value> {
    let st = ctx.engine.store().state(&ctx.account_id, kind::MAILBOX)?;
    let total = ids.len();
    let position = args.get("position").and_then(Value::as_i64).unwrap_or(0);
    let start = if position < 0 {
        (total as i64 + position).max(0) as usize
    } else {
        (position as usize).min(total)
    };
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map_or(total, |l| l as usize);
    let page: Vec<String> = ids.into_iter().skip(start).take(limit).collect();
    let mut out = json!({
        "accountId": ctx.account_id,
        "queryState": state(st),
        "canCalculateChanges": false,
        "position": start,
        "ids": page,
    });
    if opt_bool(args, "calculateTotal", false)? {
        out["total"] = json!(total);
    }
    Ok(out)
}
