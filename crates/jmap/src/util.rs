// SPDX-License-Identifier: AGPL-3.0-or-later
//! Helpers: state strings, dates, argument parsing.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

use crate::error::{MResult, MethodError};

/// Encodes a modseq as an opaque state string.
#[must_use]
pub fn state(modseq: i64) -> String {
    format!("s{modseq}")
}

/// Decodes a state string; `None` for anything we did not issue.
#[must_use]
pub fn parse_state(s: &str) -> Option<i64> {
    s.strip_prefix('s')?.parse().ok()
}

/// RFC 3339 UTC date with `Z` (RFC 8620 §1.4 UTCDate).
#[must_use]
pub fn utc_date(unix: i64) -> String {
    DateTime::<Utc>::from_timestamp(unix, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

pub fn parse_utc_date(s: &str) -> MResult<i64> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp())
        .map_err(|_| MethodError::invalid_arguments(format!("invalid UTCDate: {s}")))
}

pub type Args = Map<String, Value>;

pub fn as_object(v: Value) -> MResult<Args> {
    match v {
        Value::Object(m) => Ok(m),
        _ => Err(MethodError::invalid_arguments(
            "arguments must be an object",
        )),
    }
}

pub fn opt_str(a: &Args, k: &str) -> MResult<Option<String>> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        _ => Err(MethodError::invalid_arguments(format!(
            "{k} must be a string"
        ))),
    }
}

pub fn opt_bool(a: &Args, k: &str, default: bool) -> MResult<bool> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(MethodError::invalid_arguments(format!(
            "{k} must be a boolean"
        ))),
    }
}

pub fn opt_uint(a: &Args, k: &str) -> MResult<Option<u64>> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| {
            MethodError::invalid_arguments(format!("{k} must be an unsigned integer"))
        }),
    }
}

pub fn opt_int(a: &Args, k: &str) -> MResult<Option<i64>> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or_else(|| MethodError::invalid_arguments(format!("{k} must be an integer"))),
    }
}

/// `null` → `None`; array of strings → `Some(vec)`.
pub fn opt_str_list(a: &Args, k: &str) -> MResult<Option<Vec<String>>> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(v)) => v
            .iter()
            .map(|x| {
                x.as_str().map(str::to_owned).ok_or_else(|| {
                    MethodError::invalid_arguments(format!("{k} must be a list of strings"))
                })
            })
            .collect::<MResult<Vec<_>>>()
            .map(Some),
        _ => Err(MethodError::invalid_arguments(format!(
            "{k} must be a list"
        ))),
    }
}

/// Filters an object down to requested properties (always keeping `id`).
#[must_use]
pub fn pick(mut obj: Map<String, Value>, props: Option<&[String]>) -> Value {
    if let Some(props) = props {
        obj.retain(|k, _| k == "id" || props.iter().any(|p| p == k));
    }
    Value::Object(obj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trip() {
        assert_eq!(parse_state(&state(42)), Some(42));
        assert_eq!(parse_state("bogus"), None);
    }

    #[test]
    fn dates() {
        assert_eq!(utc_date(0), "1970-01-01T00:00:00Z");
        assert_eq!(
            parse_utc_date("2026-12-14T10:00:00Z").unwrap(),
            1_797_242_400
        );
    }
}
