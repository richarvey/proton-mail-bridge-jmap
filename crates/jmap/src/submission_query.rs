// SPDX-License-Identifier: AGPL-3.0-or-later
//! EmailSubmission/query (RFC 8621 §7.3).
//!
//! Clients ask this before sending, to learn whether an email already went
//! out. An ignored filter would answer "yes" for unsent mail, so anything we
//! do not understand is an error, never skipped.

use pmbj_store::changes::kind;
use pmbj_store::submissions::SubmissionRow;
use serde_json::{Value, json};

use crate::envelope::Ctx;
use crate::error::{MResult, MethodError};
use crate::util::{Args, parse_utc_date, state};

fn text<'a>(v: &'a Value, k: &str) -> MResult<&'a str> {
    v.as_str()
        .ok_or_else(|| MethodError::invalid_arguments(format!("{k} must be a string")))
}

/// Whether the id list `v` names `id`.
fn names(ctx: &Ctx, v: &Value, k: &str, id: &str) -> MResult<bool> {
    let list = v
        .as_array()
        .ok_or_else(|| MethodError::invalid_arguments(format!("{k} must be a list")))?;
    let mut found = false;
    for x in list {
        found |= ctx.resolve_id(text(x, k)?) == id;
    }
    Ok(found)
}

fn matches(ctx: &Ctx, filter: &Value, s: &SubmissionRow) -> MResult<bool> {
    let o = filter
        .as_object()
        .ok_or_else(|| MethodError::invalid_arguments("filter must be an object"))?;
    if let Some(op) = o.get("operator") {
        let results = o
            .get("conditions")
            .and_then(Value::as_array)
            .ok_or_else(|| MethodError::invalid_arguments("FilterOperator needs conditions"))?
            .iter()
            .map(|c| matches(ctx, c, s))
            .collect::<MResult<Vec<bool>>>()?;
        return match op.as_str() {
            Some("AND") => Ok(results.iter().all(|r| *r)),
            Some("OR") => Ok(results.iter().any(|r| *r)),
            Some("NOT") => Ok(!results.iter().any(|r| *r)),
            _ => Err(MethodError::unsupported_filter("unknown operator")),
        };
    }
    let mut all = true;
    for (k, v) in o {
        all &= match k.as_str() {
            "identityIds" => names(ctx, v, k, &s.identity_id)?,
            "emailIds" => names(ctx, v, k, &s.email_id)?,
            "threadIds" => names(ctx, v, k, &s.thread_id)?,
            "undoStatus" => text(v, k)? == s.undo_status,
            "before" => s.send_at < parse_utc_date(text(v, k)?)?,
            "after" => s.send_at >= parse_utc_date(text(v, k)?)?,
            other => {
                return Err(MethodError::unsupported_filter(format!(
                    "filter {other} is not supported"
                )));
            }
        };
    }
    Ok(all)
}

pub fn query(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let store = ctx.engine.store();
    let st = store.state(&ctx.account_id, kind::SUBMISSION)?;
    let filter = args.get("filter").filter(|v| !v.is_null());
    let mut ids = Vec::new();
    for s in store.submissions(&ctx.account_id)? {
        if filter.map_or(Ok(true), |f| matches(ctx, f, &s))? {
            ids.push(s.id);
        }
    }
    Ok(json!({
        "accountId": ctx.account_id, "queryState": state(st), "canCalculateChanges": false,
        "position": 0, "total": ids.len(), "ids": ids,
    }))
}
