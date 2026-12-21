// SPDX-License-Identifier: AGPL-3.0-or-later
// Portions derived from go-proton-api (MIT, © 2020 James Houlahan): client.go, response.go,
// manager_builder.go (headers, retry on 429/503 with Retry-After, refresh-and-replay on 401).
//! HTTP core shared by every Proton call.

use std::sync::Arc;
use std::time::Duration;

use reqwest::{Method, RequestBuilder, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::sync::{Mutex, RwLock, Semaphore};

use crate::error::{Error, HvDetails, Result, code};

/// Static configuration of a Proton connection.
#[derive(Debug, Clone)]
pub struct ProtonConfig {
    /// API base URL without a trailing slash, e.g. `https://mail.proton.me/api`.
    pub base_url: String,
    /// Value of `x-pm-appversion`. Must identify this project honestly.
    pub app_version: String,
    /// Concurrent requests allowed per account.
    pub max_concurrency: usize,
    /// How many times to retry 429/503 and network failures.
    pub max_retries: u32,
    /// Upper bound for a single back-off sleep.
    pub max_backoff: Duration,
}

impl Default for ProtonConfig {
    fn default() -> Self {
        Self {
            base_url: "https://mail.proton.me/api".to_owned(),
            app_version: pmbj_common::default_app_version(),
            max_concurrency: 4,
            max_retries: 4,
            max_backoff: Duration::from_secs(60),
        }
    }
}

/// Tokens of an authenticated Proton session.
#[derive(Clone)]
pub struct Session {
    pub uid: String,
    pub access_token: SecretString,
    pub refresh_token: SecretString,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("uid", &"[redacted]")
            .finish_non_exhaustive()
    }
}

/// Called with the new tokens whenever a refresh succeeds, so they can be persisted.
pub type RefreshHook = Arc<dyn Fn(&Session) + Send + Sync>;

/// Raw error envelope (`{"Code":..,"Error":..,"Details":..}`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ApiEnvelope {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    details: Option<serde_json::Value>,
}

/// A Proton API client for one account (or an unauthenticated one for login).
pub struct ProtonHttp {
    http: reqwest::Client,
    cfg: ProtonConfig,
    session: RwLock<Option<Session>>,
    refresh_lock: Mutex<()>,
    limiter: Semaphore,
    on_refresh: RwLock<Option<RefreshHook>>,
}

/// Installs the aws-lc-rs crypto provider (post-quantum hybrid key exchange) for rustls. Safe to call repeatedly.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

impl ProtonHttp {
    pub fn new(cfg: ProtonConfig) -> Result<Self> {
        install_crypto_provider();
        let http = reqwest::Client::builder()
            .user_agent(pmbj_common::user_agent())
            .cookie_store(true)
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| Error::Network(e.to_string()))?;
        let permits = cfg.max_concurrency.max(1);
        Ok(Self {
            http,
            cfg,
            session: RwLock::new(None),
            refresh_lock: Mutex::new(()),
            limiter: Semaphore::new(permits),
            on_refresh: RwLock::new(None),
        })
    }

    #[must_use]
    pub fn config(&self) -> &ProtonConfig {
        &self.cfg
    }

    pub async fn set_session(&self, session: Option<Session>) {
        *self.session.write().await = session;
    }

    pub async fn session(&self) -> Option<Session> {
        self.session.read().await.clone()
    }

    pub async fn set_refresh_hook(&self, hook: RefreshHook) {
        *self.on_refresh.write().await = Some(hook);
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.cfg.base_url.trim_end_matches('/'), path)
    }

    /// Sends a request built by `build`, adding auth headers, retrying transient
    /// failures, refreshing once on 401, and decoding the JSON body into `T`.
    pub async fn call<T, F>(&self, method: Method, path: &str, build: F) -> Result<T>
    where
        T: DeserializeOwned,
        F: Fn(RequestBuilder) -> RequestBuilder,
    {
        let bytes = self.call_bytes(method, path, build).await?;
        // Some write endpoints answer with an empty body.
        let body: &[u8] = if bytes.iter().all(u8::is_ascii_whitespace) {
            b"null"
        } else {
            &bytes
        };
        serde_json::from_slice(body).map_err(|e| Error::Decode(format!("{path}: {e}")))
    }

    /// Like [`call`](Self::call) but returns the raw body (attachments).
    pub async fn call_bytes<F>(&self, method: Method, path: &str, build: F) -> Result<Vec<u8>>
    where
        F: Fn(RequestBuilder) -> RequestBuilder,
    {
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| Error::Network("client shut down".into()))?;
        let mut attempt: u32 = 0;
        let mut refreshed = false;
        loop {
            attempt += 1;
            let mut rb = self
                .http
                .request(method.clone(), self.url(path))
                .header("x-pm-appversion", &self.cfg.app_version);
            if let Some(s) = self.session.read().await.as_ref() {
                rb = rb
                    .header("x-pm-uid", &s.uid)
                    .bearer_auth(s.access_token.expose_secret());
            }
            let res = match build(rb).send().await {
                Ok(r) => r,
                Err(e) => {
                    if attempt <= self.cfg.max_retries {
                        tokio::time::sleep(self.backoff(attempt, None)).await;
                        continue;
                    }
                    return Err(Error::Network(e.to_string()));
                }
            };
            let status = res.status();
            let retry_after = res
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok());
            let body = res
                .bytes()
                .await
                .map_err(|e| Error::Network(e.to_string()))?;

            if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE
            {
                if attempt <= self.cfg.max_retries {
                    let wait = self.backoff(attempt, Some(retry_after.unwrap_or(10)));
                    tracing::debug!(
                        status = status.as_u16(),
                        wait_ms = wait.as_millis() as u64,
                        "Proton asked us to back off"
                    );
                    tokio::time::sleep(wait).await;
                    continue;
                }
                return Err(to_error(status, &body));
            }
            if status == StatusCode::UNAUTHORIZED
                && !refreshed
                && self.session.read().await.is_some()
            {
                refreshed = true;
                self.refresh().await?;
                continue;
            }
            if status.is_success() {
                // JSON bodies may still carry an error code.
                if let Ok(env) = serde_json::from_slice::<ApiEnvelope>(&body)
                    && env.code != 0
                    && env.code != code::SUCCESS
                    && env.code != code::MULTI
                {
                    return Err(to_error(status, &body));
                }
                return Ok(body.to_vec());
            }
            return Err(to_error(status, &body));
        }
    }

    fn backoff(&self, attempt: u32, retry_after_secs: Option<u64>) -> Duration {
        let base = match retry_after_secs {
            Some(s) => Duration::from_secs(s),
            None => Duration::from_millis(500u64.saturating_mul(1u64 << attempt.min(6))),
        };
        let jitter = Duration::from_millis(rand::random::<u64>() % 2000);
        (base + jitter).min(self.cfg.max_backoff)
    }

    /// Refreshes the access token (go-proton-api `manager_auth.go:109-137`).
    pub async fn refresh(&self) -> Result<()> {
        let before = self
            .session
            .read()
            .await
            .clone()
            .ok_or(Error::NotLoggedIn)?;
        let _guard = self.refresh_lock.lock().await;
        // Another task may have refreshed while we waited.
        if let Some(now) = self.session.read().await.as_ref()
            && now.access_token.expose_secret() != before.access_token.expose_secret()
        {
            return Ok(());
        }
        let body = serde_json::json!({
            "UID": before.uid,
            "RefreshToken": before.refresh_token.expose_secret(),
            "ResponseType": "token",
            "GrantType": "refresh_token",
            "RedirectURI": "https://protonmail.ch",
            "State": random_state(),
        });
        let res = self
            .http
            .post(self.url("/auth/v4/refresh"))
            .header("x-pm-appversion", &self.cfg.app_version)
            .json(&body)
            .send()
            .await
            .map_err(|e| Error::Network(e.to_string()))?;
        let status = res.status();
        let bytes = res
            .bytes()
            .await
            .map_err(|e| Error::Network(e.to_string()))?;
        if status == StatusCode::BAD_REQUEST || status == StatusCode::UNPROCESSABLE_ENTITY {
            *self.session.write().await = None;
            return Err(Error::SessionExpired);
        }
        if !status.is_success() {
            return Err(to_error(status, &bytes));
        }
        let auth: crate::types::Auth =
            serde_json::from_slice(&bytes).map_err(|e| Error::Decode(format!("refresh: {e}")))?;
        let new = Session {
            uid: if auth.uid.is_empty() {
                before.uid
            } else {
                auth.uid
            },
            access_token: SecretString::from(auth.access_token),
            refresh_token: SecretString::from(auth.refresh_token),
        };
        *self.session.write().await = Some(new.clone());
        if let Some(hook) = self.on_refresh.read().await.as_ref() {
            hook(&new);
        }
        Ok(())
    }
}

fn random_state() -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    (0..32)
        .map(|_| CHARS[rand::random::<usize>() % CHARS.len()] as char)
        .collect()
}

/// Maps an error response to [`Error`].
pub(crate) fn to_error(status: StatusCode, body: &[u8]) -> Error {
    let env: Option<ApiEnvelope> = serde_json::from_slice(body).ok();
    let (code, message, details) = match env {
        Some(e) => (e.code, e.error.unwrap_or_default(), e.details),
        None => (0, String::new(), None),
    };
    match code {
        code::HUMAN_VERIFICATION_REQUIRED => {
            let hv = details
                .and_then(|d| serde_json::from_value::<HvDetails>(d).ok())
                .unwrap_or(HvDetails {
                    human_verification_methods: Vec::new(),
                    human_verification_token: String::new(),
                });
            Error::HumanVerification(hv)
        }
        code::APP_VERSION_MISSING
        | code::APP_VERSION_INVALID
        | code::APP_VERSION_BAD
        | code::APP_VERSION_SECTION_INVALID => Error::AppVersionRejected(message),
        code::PASSWORD_WRONG => Error::WrongPassword,
        code::AUTH_REFRESH_TOKEN_INVALID => Error::SessionExpired,
        _ => Error::Api {
            status: status.as_u16(),
            code,
            message: if message.is_empty() {
                status.canonical_reason().unwrap_or("error").to_owned()
            } else {
                message
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_hv_error() {
        let body = br#"{"Code":9001,"Error":"HV","Details":{"HumanVerificationMethods":["captcha"],"HumanVerificationToken":"t"}}"#;
        match to_error(StatusCode::UNPROCESSABLE_ENTITY, body) {
            Error::HumanVerification(hv) => assert_eq!(hv.human_verification_token, "t"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn maps_app_version_error() {
        let body = br#"{"Code":5003,"Error":"Bad app version"}"#;
        assert!(matches!(
            to_error(StatusCode::BAD_REQUEST, body),
            Error::AppVersionRejected(_)
        ));
    }

    #[test]
    fn maps_unknown_app_section_error() {
        for body in [
            &br#"{"Code":2064,"Error":"Invalid section name","Details":{}}"#[..],
            &br#"{"Code":5002,"Error":"Invalid app version","Details":{}}"#[..],
        ] {
            assert!(matches!(
                to_error(StatusCode::BAD_REQUEST, body),
                Error::AppVersionRejected(_)
            ));
        }
    }
}
