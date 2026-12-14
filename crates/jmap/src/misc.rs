// SPDX-License-Identifier: AGPL-3.0-or-later
//! /changes for every type, Thread/get, Identity/get and SearchSnippet/get.

use pmbj_store::changes::{ChangesResult, kind};
use serde_json::{Value, json};

use crate::envelope::Ctx;
use crate::error::{MResult, MethodError};
use crate::util::{Args, opt_str_list, parse_state, pick, state};

/// Foo/changes (RFC 8620 §5.2).
pub fn changes(ctx: &mut Ctx, args: Args, kind_: &str, updated_props: bool) -> MResult<Value> {
    let since = args
        .get("sinceState")
        .and_then(Value::as_str)
        .ok_or_else(|| MethodError::invalid_arguments("sinceState is required"))?;
    let since = parse_state(since).ok_or_else(MethodError::cannot_calculate_changes)?;
    let max = match args.get("maxChanges") {
        None | Some(Value::Null) => 5000,
        Some(v) => match v.as_u64() {
            Some(n) if n > 0 => n as usize,
            _ => {
                return Err(MethodError::invalid_arguments(
                    "maxChanges must be a positive integer",
                ));
            }
        },
    };
    match ctx
        .engine
        .store()
        .changes(&ctx.account_id, kind_, since, max)?
    {
        ChangesResult::CannotCalculate => Err(MethodError::cannot_calculate_changes()),
        ChangesResult::Ok(c) => {
            let mut out = json!({
                "accountId": ctx.account_id,
                "oldState": state(c.old_state),
                "newState": state(c.new_state),
                "hasMoreChanges": c.has_more,
                "created": c.created,
                "updated": c.updated,
                "destroyed": c.destroyed,
            });
            if updated_props {
                out["updatedProperties"] = Value::Null;
            }
            Ok(out)
        }
    }
}

pub fn thread_get(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let store = ctx.engine.store();
    let st = store.state(&ctx.account_id, kind::THREAD)?;
    let ids = opt_str_list(&args, "ids")?
        .ok_or_else(|| MethodError::new("requestTooLarge", "Thread/get needs explicit ids"))?;
    if ids.len() > ctx.limits.max_objects_in_get {
        return Err(MethodError::new("requestTooLarge", "too many ids"));
    }
    let mut list = Vec::new();
    let mut not_found = Vec::new();
    for id in ids {
        let id = ctx.resolve_id(&id);
        match store.thread_email_ids(&ctx.account_id, &id)? {
            Some(emails) => list.push(json!({ "id": id, "emailIds": emails })),
            None => not_found.push(id),
        }
    }
    Ok(
        json!({ "accountId": ctx.account_id, "state": state(st), "list": list, "notFound": not_found }),
    )
}

pub fn identity_get(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let store = ctx.engine.store();
    let st = store.state(&ctx.account_id, kind::IDENTITY)?;
    let props = opt_str_list(&args, "properties")?;
    let ids = opt_str_list(&args, "ids")?;
    let all = store.identities(&ctx.account_id)?;
    let mut list = Vec::new();
    let mut not_found = Vec::new();
    let to_json = |i: &pmbj_store::identities::IdentityRow| {
        let o = json!({
            "id": i.id, "name": i.name, "email": i.email, "replyTo": null, "bcc": null,
            "textSignature": "", "htmlSignature": "", "mayDelete": false,
        });
        match o {
            Value::Object(m) => pick(m, props.as_deref()),
            other => other,
        }
    };
    match ids {
        None => list.extend(all.iter().filter(|i| i.may_send).map(to_json)),
        Some(ids) => {
            for id in ids {
                match all.iter().find(|i| i.id == id) {
                    Some(i) => list.push(to_json(i)),
                    None => not_found.push(id),
                }
            }
        }
    }
    Ok(
        json!({ "accountId": ctx.account_id, "state": state(st), "list": list, "notFound": not_found }),
    )
}

/// SearchSnippet/get (RFC 8621 §5): highlights matching terms in subject and preview.
pub async fn search_snippets(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let email_ids = opt_str_list(&args, "emailIds")?
        .ok_or_else(|| MethodError::invalid_arguments("emailIds is required"))?;
    let terms: Vec<String> = match args.get("filter").filter(|f| !f.is_null()) {
        Some(f) => {
            let mut t = Vec::new();
            collect_terms(f, &mut t);
            t
        }
        None => Vec::new(),
    };
    let store = ctx.engine.store();
    let mut list = Vec::new();
    let mut not_found = Vec::new();
    for id in email_ids {
        let Some(row) = store.email(&ctx.account_id, &id)? else {
            not_found.push(id);
            continue;
        };
        let body_text = store
            .body(row.rowid)?
            .map(|raw| pmbj_engine::body::extract_text(&raw).1)
            .unwrap_or_default();
        list.push(json!({
            "emailId": id,
            "subject": highlight(&row.subject, &terms, usize::MAX),
            "preview": snippet(&body_text, &terms),
        }));
    }
    Ok(json!({ "accountId": ctx.account_id, "list": list, "notFound": not_found }))
}

fn collect_terms(f: &Value, out: &mut Vec<String>) {
    if let Some(conds) = f.get("conditions").and_then(Value::as_array) {
        if f.get("operator").and_then(Value::as_str) != Some("NOT") {
            conds.iter().for_each(|c| collect_terms(c, out));
        }
        return;
    }
    for k in ["text", "subject", "body"] {
        if let Some(s) = f.get(k).and_then(Value::as_str) {
            out.extend(s.split_whitespace().map(str::to_lowercase));
        }
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// HTML-escapes `text` and wraps term matches in `<mark>` (RFC 8621 §5.1).
fn highlight(text: &str, terms: &[String], max_chars: usize) -> Value {
    if terms.is_empty() {
        return Value::Null;
    }
    let lower = text.to_lowercase();
    if !terms.iter().any(|t| lower.contains(t.as_str())) {
        return Value::Null;
    }
    let mut out = String::new();
    for word in text.split_inclusive(char::is_whitespace) {
        let w = word.trim_end();
        let hit = terms.iter().any(|t| w.to_lowercase().contains(t.as_str()));
        if hit {
            out.push_str(&format!("<mark>{}</mark>{}", escape(w), &word[w.len()..]));
        } else {
            out.push_str(&escape(word));
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    json!(out)
}

fn snippet(body: &str, terms: &[String]) -> Value {
    let flat: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = flat.to_lowercase();
    let Some(pos) = terms.iter().filter_map(|t| lower.find(t.as_str())).min() else {
        return Value::Null;
    };
    let start = flat[..pos]
        .char_indices()
        .rev()
        .nth(60)
        .map_or(0, |(i, _)| i);
    let window: String = flat[start..].chars().take(255).collect();
    highlight(&window, terms, 255)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_escapes_and_marks() {
        let v = highlight("Lunch <today> at noon", &["lunch".into()], usize::MAX);
        assert_eq!(v, json!("<mark>Lunch</mark> &lt;today&gt; at noon"));
        assert_eq!(highlight("nothing", &["x".into()], 10), Value::Null);
    }
}
