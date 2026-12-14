// SPDX-License-Identifier: AGPL-3.0-or-later
//! JMAP method-level errors (RFC 8620 §3.6.2) and SetErrors (§5.3).

use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct MethodError {
    pub kind: &'static str,
    pub description: Option<String>,
}

impl MethodError {
    #[must_use]
    pub fn new(kind: &'static str, description: impl Into<String>) -> Self {
        Self {
            kind,
            description: Some(description.into()),
        }
    }
    #[must_use]
    pub fn invalid_arguments(d: impl Into<String>) -> Self {
        Self::new("invalidArguments", d)
    }
    #[must_use]
    pub fn server_fail(d: impl Into<String>) -> Self {
        Self::new("serverFail", d)
    }
    #[must_use]
    pub fn unsupported_filter(d: impl Into<String>) -> Self {
        Self::new("unsupportedFilter", d)
    }
    #[must_use]
    pub fn unsupported_sort(d: impl Into<String>) -> Self {
        Self::new("unsupportedSort", d)
    }
    #[must_use]
    pub fn cannot_calculate_changes() -> Self {
        Self {
            kind: "cannotCalculateChanges",
            description: None,
        }
    }
    #[must_use]
    pub fn account_not_found() -> Self {
        Self {
            kind: "accountNotFound",
            description: None,
        }
    }
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut v = json!({ "type": self.kind });
        if let Some(d) = &self.description {
            v["description"] = json!(d);
        }
        v
    }
}

impl From<pmbj_store::Error> for MethodError {
    fn from(e: pmbj_store::Error) -> Self {
        match e {
            pmbj_store::Error::Invalid(m) => Self::invalid_arguments(m),
            other => {
                tracing::error!(error = %other, "store error");
                Self::server_fail("internal storage error")
            }
        }
    }
}

impl From<pmbj_engine::Error> for MethodError {
    fn from(e: pmbj_engine::Error) -> Self {
        match e {
            pmbj_engine::Error::Store(s) => s.into(),
            pmbj_engine::Error::Invalid(m) => Self::invalid_arguments(m),
            pmbj_engine::Error::NotConnected(_) => {
                Self::new("serverUnavailable", "the Proton account is not connected")
            }
            other => {
                tracing::warn!(error = %other, "engine error");
                Self::new("serverUnavailable", other.to_string())
            }
        }
    }
}

/// A SetError for one object in a /set call.
#[must_use]
pub fn set_error(kind: &str, description: impl Into<String>) -> Value {
    json!({ "type": kind, "description": description.into() })
}

#[must_use]
pub fn set_error_props(kind: &str, description: impl Into<String>, props: &[&str]) -> Value {
    json!({ "type": kind, "description": description.into(), "properties": props })
}

pub type MResult<T> = Result<T, MethodError>;
