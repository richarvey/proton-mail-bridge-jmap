// SPDX-License-Identifier: AGPL-3.0-or-later
//! The JMAP request envelope (RFC 8620 §3): parsing, result references (§3.7),
//! capability checks and sequential method dispatch.

use std::collections::HashMap;
use std::sync::Arc;

use pmbj_engine::Engine;
use serde_json::{Map, Value, json};

use crate::error::{MResult, MethodError};
use crate::{CAP_CORE, CAP_MAIL, CAP_SUBMISSION, Limits, methods};

/// Request-level problem (RFC 8620 §3.6.1), answered with HTTP 400.
#[derive(Debug)]
pub struct Problem {
    pub kind: &'static str,
    pub detail: String,
    pub limit: Option<&'static str>,
}

impl Problem {
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "type": format!("urn:ietf:params:jmap:error:{}", self.kind),
            "status": 400,
            "detail": self.detail,
        });
        if let Some(l) = self.limit {
            v["limit"] = json!(l);
        }
        v
    }
}

/// Per-request context handed to every method.
pub struct Ctx {
    pub engine: Arc<Engine>,
    pub account_id: String,
    /// Creation ids from earlier /set calls in this request (§5.3).
    pub created_ids: HashMap<String, String>,
    /// Extra responses a method emits (e.g. the implicit Email/set of
    /// EmailSubmission/set onSuccessUpdateEmail).
    pub extra: Vec<(String, Value)>,
    pub limits: Limits,
    pub using: Vec<String>,
}

impl Ctx {
    /// Checks the `accountId` argument against the token's account.
    pub fn check_account(&self, args: &Map<String, Value>) -> MResult<()> {
        match args.get("accountId").and_then(Value::as_str) {
            Some(a) if a == self.account_id => Ok(()),
            Some(_) => Err(MethodError::account_not_found()),
            None => Err(MethodError::invalid_arguments("accountId is required")),
        }
    }

    /// Resolves `#creationId` references to real ids.
    #[must_use]
    pub fn resolve_id(&self, id: &str) -> String {
        match id.strip_prefix('#') {
            Some(c) => self
                .created_ids
                .get(c)
                .cloned()
                .unwrap_or_else(|| id.to_owned()),
            None => id.to_owned(),
        }
    }
}

fn capability_for(method: &str) -> &'static str {
    match method.split('/').next().unwrap_or("") {
        "Core" => CAP_CORE,
        "Identity" | "EmailSubmission" => CAP_SUBMISSION,
        _ => CAP_MAIL,
    }
}

/// Evaluates a JSON Pointer with the JMAP `*` extension (RFC 8620 §3.7).
fn pointer(v: &Value, path: &str) -> Option<Value> {
    if path.is_empty() {
        return Some(v.clone());
    }
    let mut parts = path.strip_prefix('/')?.splitn(2, '/');
    let head = parts.next()?.replace("~1", "/").replace("~0", "~");
    let rest = parts.next().map(|r| format!("/{r}")).unwrap_or_default();
    match v {
        Value::Array(items) if head == "*" => {
            let mut out = Vec::new();
            for it in items {
                match pointer(it, &rest)? {
                    Value::Array(inner) => out.extend(inner),
                    other => out.push(other),
                }
            }
            Some(Value::Array(out))
        }
        Value::Array(items) => pointer(items.get(head.parse::<usize>().ok()?)?, &rest),
        Value::Object(m) => pointer(m.get(&head)?, &rest),
        _ => None,
    }
}

fn resolve_refs(
    args: Map<String, Value>,
    done: &[(String, Value, String)],
) -> MResult<Map<String, Value>> {
    let mut out = Map::new();
    for (k, v) in args {
        let Some(name) = k.strip_prefix('#') else {
            out.insert(k, v);
            continue;
        };
        let bad = || {
            MethodError::new(
                "invalidResultReference",
                format!("could not resolve #{name}"),
            )
        };
        let result_of = v.get("resultOf").and_then(Value::as_str).ok_or_else(bad)?;
        let ref_name = v.get("name").and_then(Value::as_str).ok_or_else(bad)?;
        let path = v.get("path").and_then(Value::as_str).ok_or_else(bad)?;
        let (_, resp, _) = done
            .iter()
            .find(|(n, _, id)| id == result_of && n == ref_name)
            .ok_or_else(bad)?;
        let value = pointer(resp, path).ok_or_else(bad)?;
        if out.contains_key(name) {
            return Err(MethodError::invalid_arguments(format!(
                "both {name} and #{name} given"
            )));
        }
        out.insert(name.to_owned(), value);
    }
    Ok(out)
}

/// Processes a parsed request body. Returns the response object or a problem.
pub async fn process(
    engine: Arc<Engine>,
    account_id: String,
    limits: Limits,
    body: Value,
) -> Result<Value, Problem> {
    let not_request = |d: &str| Problem {
        kind: "notRequest",
        detail: d.to_owned(),
        limit: None,
    };
    let obj = body
        .as_object()
        .ok_or_else(|| not_request("request must be an object"))?;
    let using: Vec<String> = obj
        .get("using")
        .and_then(Value::as_array)
        .ok_or_else(|| not_request("using is required"))?
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    // Clients such as jmap-client list every IETF capability they know in every
    // request. Ignore unknown IETF JMAP capabilities (their methods still fail
    // with unknownMethod) and reject anything else, as RFC 8620 §3.6.1 describes.
    for u in &using {
        if ![CAP_CORE, CAP_MAIL, CAP_SUBMISSION].contains(&u.as_str())
            && !u.starts_with("urn:ietf:params:jmap:")
        {
            return Err(Problem {
                kind: "unknownCapability",
                detail: format!("unknown capability {u}"),
                limit: None,
            });
        }
    }
    let calls = obj
        .get("methodCalls")
        .and_then(Value::as_array)
        .ok_or_else(|| not_request("methodCalls is required"))?;
    if calls.len() > limits.max_calls_in_request {
        return Err(Problem {
            kind: "limit",
            detail: "too many method calls".into(),
            limit: Some("maxCallsInRequest"),
        });
    }
    let created_ids: HashMap<String, String> = obj
        .get("createdIds")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let echo_created = obj.contains_key("createdIds");

    let mut ctx = Ctx {
        engine,
        account_id,
        created_ids,
        extra: Vec::new(),
        limits,
        using,
    };
    let mut done: Vec<(String, Value, String)> = Vec::new();
    for call in calls {
        let triple = call
            .as_array()
            .filter(|a| a.len() == 3)
            .ok_or_else(|| not_request("bad invocation"))?;
        let name = triple[0]
            .as_str()
            .ok_or_else(|| not_request("bad method name"))?
            .to_owned();
        let call_id = triple[2]
            .as_str()
            .ok_or_else(|| not_request("bad call id"))?
            .to_owned();
        let args = triple[1]
            .as_object()
            .cloned()
            .ok_or_else(|| not_request("arguments must be an object"))?;

        let result = if !ctx.using.iter().any(|u| u == capability_for(&name)) {
            Err(MethodError::new(
                "unknownMethod",
                format!("{name} needs capability {}", capability_for(&name)),
            ))
        } else {
            match resolve_refs(args, &done) {
                Ok(args) => methods::call(&mut ctx, &name, args).await,
                Err(e) => Err(e),
            }
        };
        match result {
            Ok(v) => done.push((name, v, call_id.clone())),
            Err(e) => done.push(("error".to_owned(), e.to_json(), call_id.clone())),
        }
        for (n, v) in std::mem::take(&mut ctx.extra) {
            done.push((n, v, call_id.clone()));
        }
    }
    let responses: Vec<Value> = done
        .into_iter()
        .map(|(n, v, id)| json!([n, v, id]))
        .collect();
    let session_state = crate::session::session_state(&ctx.engine, &ctx.account_id);
    let mut out = json!({ "methodResponses": responses, "sessionState": session_state });
    if echo_created {
        out["createdIds"] = json!(ctx.created_ids);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_supports_star() {
        let v = json!({ "list": [ { "id": "a", "ids": ["x","y"] }, { "id": "b", "ids": ["z"] } ] });
        assert_eq!(pointer(&v, "/list/*/id"), Some(json!(["a", "b"])));
        assert_eq!(pointer(&v, "/list/*/ids"), Some(json!(["x", "y", "z"])));
        assert_eq!(pointer(&v, "/list/1/id"), Some(json!("b")));
        assert_eq!(pointer(&v, "/nope"), None);
    }

    #[test]
    fn resolves_reference() {
        let done = vec![(
            "Email/query".to_owned(),
            json!({ "ids": ["e1"] }),
            "c0".to_owned(),
        )];
        let args = json!({ "#ids": { "resultOf": "c0", "name": "Email/query", "path": "/ids" } });
        let out = resolve_refs(args.as_object().cloned().unwrap(), &done).unwrap();
        assert_eq!(out["ids"], json!(["e1"]));
        let bad = json!({ "#ids": { "resultOf": "c9", "name": "Email/query", "path": "/ids" } });
        assert_eq!(
            resolve_refs(bad.as_object().cloned().unwrap(), &done)
                .unwrap_err()
                .kind,
            "invalidResultReference"
        );
    }
}
