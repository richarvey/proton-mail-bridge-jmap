// SPDX-License-Identifier: AGPL-3.0-or-later
// Portions derived from go-proton-api (MIT, © 2020 James Houlahan): response.go, hv.go.
//! Errors returned by the Proton client.

use serde::Deserialize;

/// Proton API response codes we act on (go-proton-api `response.go:20-32`).
pub mod code {
    pub const SUCCESS: i64 = 1000;
    pub const MULTI: i64 = 1001;
    /// Not in go-proton-api. Observed 2026-12-16: the live API returns it for
    /// an `x-pm-appversion` whose app ("section") name it doesn't know.
    pub const APP_VERSION_SECTION_INVALID: i64 = 2064;
    pub const APP_VERSION_MISSING: i64 = 5001;
    /// Not in go-proton-api. Observed 2026-12-21 on every endpoint past
    /// `/tests/ping` for `external-mail-…` app versions: "Invalid app version".
    pub const APP_VERSION_INVALID: i64 = 5002;
    pub const APP_VERSION_BAD: i64 = 5003;
    pub const PASSWORD_WRONG: i64 = 8002;
    pub const HUMAN_VERIFICATION_REQUIRED: i64 = 9001;
    pub const AUTH_REFRESH_TOKEN_INVALID: i64 = 10013;
}

/// Details of a human-verification challenge (go-proton-api `hv.go:11-15`).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct HvDetails {
    #[serde(default)]
    pub human_verification_methods: Vec<String>,
    #[serde(default)]
    pub human_verification_token: String,
}

impl HvDetails {
    /// The official page where the operator completes verification in their own
    /// browser (same URL Bridge uses, `internal/hv/hv_default.go:28-32`).
    #[must_use]
    pub fn verify_url(&self) -> String {
        format!(
            "https://verify.proton.me/?methods={}&token={}",
            self.human_verification_methods.join(","),
            self.human_verification_token
        )
    }

    /// Value of the `x-pm-human-verification-token-type` header.
    #[must_use]
    pub fn token_type(&self) -> String {
        self.human_verification_methods.join(",")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network error talking to Proton: {0}")]
    Network(String),
    #[error("Proton API error {code} (HTTP {status}): {message}")]
    Api {
        status: u16,
        code: i64,
        message: String,
    },
    #[error("Proton requires human verification; complete it at {}", .0.verify_url())]
    HumanVerification(HvDetails),
    #[error(
        "Proton rejected the app version header ({0}). This project identifies itself honestly and will not \
         impersonate another app; stopping."
    )]
    AppVersionRejected(String),
    #[error("wrong username or password")]
    WrongPassword,
    #[error("this account only offers FIDO2 security-key 2FA, which is not supported yet")]
    Fido2Unsupported,
    #[error("Proton's SRP server proof did not match; refusing to continue")]
    ServerProofMismatch,
    #[error("the Proton session has expired or was revoked; log in again")]
    SessionExpired,
    #[error("not logged in")]
    NotLoggedIn,
    #[error("cryptography error: {0}")]
    Crypto(String),
    #[error("could not decode Proton response: {0}")]
    Decode(String),
    #[error("{0}")]
    Invalid(String),
}

impl Error {
    /// True for failures worth retrying later (network trouble, server busy).
    #[must_use]
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Network(_) => true,
            Error::Api { status, .. } => matches!(status, 408 | 429 | 500 | 502 | 503 | 504),
            _ => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<proton_crypto::CryptoError> for Error {
    fn from(e: proton_crypto::CryptoError) -> Self {
        Error::Crypto(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_url_matches_bridge_format() {
        let hv = HvDetails {
            human_verification_methods: vec!["captcha".into(), "email".into()],
            human_verification_token: "tok".into(),
        };
        assert_eq!(
            hv.verify_url(),
            "https://verify.proton.me/?methods=captcha,email&token=tok"
        );
        assert_eq!(hv.token_type(), "captcha,email");
    }
}
