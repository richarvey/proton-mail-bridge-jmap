// SPDX-License-Identifier: AGPL-3.0-or-later
//! Email/query and Email/queryChanges (RFC 8621 §4.4, RFC 8620 §5.5-5.6).

use pmbj_store::changes::{ChangesResult, kind};
use pmbj_store::mail_query::{Condition, Filter, Sort, SortKey, ThreadKw};
use serde_json::{Value, json};

use crate::envelope::Ctx;
use crate::error::{MResult, MethodError};
use crate::util::{Args, opt_bool, parse_state, parse_utc_date, state};

fn s(v: &Value, k: &str) -> MResult<String> {
    v.as_str()
        .map(str::to_owned)
        .ok_or_else(|| MethodError::invalid_arguments(format!("{k} must be a string")))
}

fn keyword(v: &Value, k: &str) -> MResult<String> {
    let kw = s(v, k)?.to_ascii_lowercase();
    if kw.is_empty()
        || kw.len() > 255
        || kw
            .chars()
            .any(|c| c.is_control() || "()[]{}% *\"\\".contains(c))
    {
        return Err(MethodError::invalid_arguments(format!(
            "invalid keyword in {k}"
        )));
    }
    Ok(kw)
}

/// The `header` condition: `[name]` or `[name, text]`. Message-ID is the only
/// header we store for every email, so it is the only one we can search.
fn message_id_header(v: &Value) -> MResult<String> {
    let list = v
        .as_array()
        .filter(|l| (1..=2).contains(&l.len()))
        .ok_or_else(|| MethodError::invalid_arguments("header must be [name] or [name, text]"))?;
    if !s(&list[0], "header")?.eq_ignore_ascii_case("message-id") {
        return Err(MethodError::unsupported_filter(
            "only the Message-ID header can be searched",
        ));
    }
    list.get(1)
        .map_or_else(|| Ok(String::new()), |t| s(t, "header"))
}

pub(crate) fn parse_filter(ctx: &Ctx, v: &Value) -> MResult<Filter> {
    let o = v
        .as_object()
        .ok_or_else(|| MethodError::invalid_arguments("filter must be an object"))?;
    if let Some(op) = o.get("operator") {
        let conds = o
            .get("conditions")
            .and_then(Value::as_array)
            .ok_or_else(|| MethodError::invalid_arguments("FilterOperator needs conditions"))?
            .iter()
            .map(|c| parse_filter(ctx, c))
            .collect::<MResult<Vec<_>>>()?;
        return match op.as_str() {
            Some("AND") => Ok(Filter::And(conds)),
            Some("OR") => Ok(Filter::Or(conds)),
            Some("NOT") => Ok(Filter::Not(conds)),
            _ => Err(MethodError::unsupported_filter("unknown operator")),
        };
    }
    let mut c = Condition::default();
    for (k, v) in o {
        match k.as_str() {
            "inMailbox" => c.in_mailbox = Some(ctx.resolve_id(&s(v, k)?)),
            "inMailboxOtherThan" => {
                c.in_mailbox_other_than = v
                    .as_array()
                    .ok_or_else(|| {
                        MethodError::invalid_arguments("inMailboxOtherThan must be a list")
                    })?
                    .iter()
                    .map(|x| s(x, k).map(|i| ctx.resolve_id(&i)))
                    .collect::<MResult<_>>()?;
            }
            "before" => c.before = Some(parse_utc_date(&s(v, k)?)?),
            "after" => c.after = Some(parse_utc_date(&s(v, k)?)?),
            "minSize" => c.min_size = v.as_i64(),
            "maxSize" => c.max_size = v.as_i64(),
            "hasKeyword" => c.has_keyword = Some(keyword(v, k)?),
            "notKeyword" => c.not_keyword = Some(keyword(v, k)?),
            "allInThreadHaveKeyword" => c.thread_keyword = Some((ThreadKw::All, keyword(v, k)?)),
            "someInThreadHaveKeyword" => c.thread_keyword = Some((ThreadKw::Some, keyword(v, k)?)),
            "noneInThreadHaveKeyword" => c.thread_keyword = Some((ThreadKw::None, keyword(v, k)?)),
            "hasAttachment" => c.has_attachment = v.as_bool(),
            "text" => c.text = Some(s(v, k)?),
            "from" => c.from = Some(s(v, k)?),
            "to" => c.to = Some(s(v, k)?),
            "cc" => c.cc = Some(s(v, k)?),
            "bcc" => c.bcc = Some(s(v, k)?),
            "subject" => c.subject = Some(s(v, k)?),
            "body" => c.body = Some(s(v, k)?),
            "header" => c.message_id = Some(message_id_header(v)?),
            other => {
                return Err(MethodError::unsupported_filter(format!(
                    "filter {other} is not supported"
                )));
            }
        }
    }
    Ok(Filter::Cond(Box::new(c)))
}

pub(crate) fn parse_sort(args: &Args) -> MResult<Vec<Sort>> {
    let Some(list) = args.get("sort").filter(|v| !v.is_null()) else {
        return Ok(vec![Sort {
            key: SortKey::ReceivedAt,
            ascending: false,
            keyword: None,
        }]);
    };
    let list = list
        .as_array()
        .ok_or_else(|| MethodError::invalid_arguments("sort must be a list"))?;
    list.iter()
        .map(|c| {
            let prop = c.get("property").and_then(Value::as_str).unwrap_or("");
            let ascending = c
                .get("isAscending")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let key = match prop {
                "receivedAt" | "sentAt" => SortKey::ReceivedAt,
                "size" => SortKey::Size,
                "subject" => SortKey::Subject,
                "from" => SortKey::From,
                "to" => SortKey::To,
                "hasKeyword" => SortKey::HasKeyword,
                other => {
                    return Err(MethodError::unsupported_sort(format!(
                        "cannot sort by {other}"
                    )));
                }
            };
            let keyword = c
                .get("keyword")
                .and_then(Value::as_str)
                .map(str::to_ascii_lowercase);
            if key == SortKey::HasKeyword && keyword.is_none() {
                return Err(MethodError::invalid_arguments(
                    "hasKeyword sort needs a keyword",
                ));
            }
            Ok(Sort {
                key,
                ascending,
                keyword,
            })
        })
        .collect()
}

fn run(ctx: &Ctx, args: &Args) -> MResult<(Vec<String>, bool)> {
    let filter = match args.get("filter").filter(|v| !v.is_null()) {
        Some(f) => Some(parse_filter(ctx, f)?),
        None => None,
    };
    let sort = parse_sort(args)?;
    let collapse = opt_bool(args, "collapseThreads", false)?;
    let ids = ctx
        .engine
        .store()
        .query_emails(&ctx.account_id, filter.as_ref(), &sort, collapse)?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    // Queries without text or keyword filters over the default sort can track changes.
    let simple = !collapse
        && args.get("sort").is_none_or(|s| {
            s.is_null() || s == &json!([{"property":"receivedAt","isAscending":false}])
        });
    Ok((ids, simple))
}

pub fn query(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let st = ctx.engine.store().state(&ctx.account_id, kind::EMAIL)?;
    let (ids, simple) = run(ctx, &args)?;
    let total = ids.len();
    let mut start = match args.get("position").and_then(Value::as_i64).unwrap_or(0) {
        p if p < 0 => (total as i64 + p).max(0) as usize,
        p => (p as usize).min(total),
    };
    if let Some(anchor) = args.get("anchor").and_then(Value::as_str) {
        let anchor = ctx.resolve_id(anchor);
        let idx = ids
            .iter()
            .position(|i| *i == anchor)
            .ok_or_else(|| MethodError::new("anchorNotFound", "anchor is not in the results"))?;
        let off = args
            .get("anchorOffset")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        start = (idx as i64 + off).clamp(0, total as i64) as usize;
    }
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map_or(ctx.limits.max_objects_in_get, |l| {
            (l as usize).min(ctx.limits.max_objects_in_get)
        });
    let page: Vec<&String> = ids.iter().skip(start).take(limit).collect();
    let mut out = json!({
        "accountId": ctx.account_id,
        "queryState": state(st),
        "canCalculateChanges": simple,
        "position": start,
        "ids": page,
        "limit": limit,
    });
    if opt_bool(&args, "calculateTotal", false)? {
        out["total"] = json!(total);
    }
    Ok(out)
}

/// Email/queryChanges for queries over the default sort: replays Email changes
/// and reports removals plus additions at their current positions.
pub fn query_changes(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let since = args
        .get("sinceQueryState")
        .and_then(Value::as_str)
        .and_then(parse_state)
        .ok_or_else(MethodError::cannot_calculate_changes)?;
    let (ids, simple) = run(ctx, &args)?;
    if !simple {
        return Err(MethodError::cannot_calculate_changes());
    }
    let max = args
        .get("maxChanges")
        .and_then(Value::as_u64)
        .map_or(usize::MAX, |m| m as usize);
    let ChangesResult::Ok(ch) =
        ctx.engine
            .store()
            .changes(&ctx.account_id, kind::EMAIL, since, usize::MAX)?
    else {
        return Err(MethodError::cannot_calculate_changes());
    };
    let touched: Vec<&String> = ch
        .created
        .iter()
        .chain(&ch.updated)
        .chain(&ch.destroyed)
        .collect();
    if touched.len() > max {
        return Err(MethodError::new(
            "tooManyChanges",
            "more changes than maxChanges",
        ));
    }
    // Any touched email may have left or (re)entered the results.
    let removed: Vec<&String> = touched.clone();
    let added: Vec<Value> = ids
        .iter()
        .enumerate()
        .filter(|(_, id)| touched.contains(id))
        .map(|(i, id)| json!({ "id": id, "index": i }))
        .collect();
    let mut out = json!({
        "accountId": ctx.account_id,
        "oldQueryState": state(since),
        "newQueryState": state(ch.new_state),
        "removed": removed,
        "added": added,
    });
    if opt_bool(&args, "calculateTotal", false)? {
        out["total"] = json!(ids.len());
    }
    Ok(out)
}
