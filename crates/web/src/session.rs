// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admin sessions, CSRF tokens, the loopback guard and login throttling.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use subtle::ConstantTimeEq;

use crate::WebState;
use crate::pending::Pending;

pub const COOKIE: &str = "pmbj_admin";
const SESSION_SECS: i64 = 8 * 3600;

fn now() -> i64 {
    pmbj_store::now()
}

fn random_hex(n: usize) -> String {
    (0..n)
        .map(|_| format!("{:02x}", rand::random::<u8>()))
        .collect()
}

struct Sess {
    csrf: String,
    expires: i64,
}

#[derive(Default)]
pub struct Sessions {
    inner: Mutex<HashMap<String, Sess>>,
    /// Single-use sign-in links for the desktop app (token -> expiry).
    one_time: Mutex<HashMap<String, i64>>,
    failures: Mutex<Vec<i64>>,
    pub(crate) pending: Mutex<HashMap<String, Pending>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

impl Sessions {
    /// Creates a session; returns (cookie value, csrf token).
    pub fn create(&self) -> (String, String) {
        let id = random_hex(32);
        let csrf = random_hex(32);
        let mut m = lock(&self.inner);
        let t = now();
        m.retain(|_, s| s.expires > t);
        m.insert(
            id.clone(),
            Sess {
                csrf: csrf.clone(),
                expires: t + SESSION_SECS,
            },
        );
        (id, csrf)
    }

    fn get(&self, id: &str) -> Option<String> {
        let m = lock(&self.inner);
        m.get(id)
            .filter(|s| s.expires > now())
            .map(|s| s.csrf.clone())
    }

    /// Issues a sign-in link token valid once, for 60 seconds.
    pub fn issue_one_time(&self) -> String {
        let t = random_hex(32);
        let mut m = lock(&self.one_time);
        let now_ = now();
        m.retain(|_, exp| *exp > now_);
        m.insert(t.clone(), now_ + 60);
        t
    }

    /// Consumes a one-time token; true if it was valid.
    pub fn redeem_one_time(&self, token: &str) -> bool {
        let mut m = lock(&self.one_time);
        matches!(m.remove(token), Some(exp) if exp > now())
    }

    pub fn destroy(&self, id: &str) {
        lock(&self.inner).remove(id);
    }

    /// True if too many failed admin logins happened in the last 5 minutes.
    pub fn throttled(&self) -> bool {
        let mut f = lock(&self.failures);
        let t = now();
        f.retain(|x| *x > t - 300);
        f.len() >= 10
    }

    pub fn record_failure(&self) {
        lock(&self.failures).push(now());
    }
}

/// Session cookie value from the request, if any.
fn cookie(parts: &Parts) -> Option<String> {
    parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_owned())
}

/// Refuses non-loopback clients unless `--admin-remote` was given.
pub fn allowed(parts: &Parts, state: &WebState) -> bool {
    if state.admin_remote {
        return true;
    }
    parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|ci| ci.0.ip().is_loopback())
}

/// A request from a signed-in admin.
pub struct Admin {
    pub id: String,
    pub csrf: String,
}

impl Admin {
    /// Constant-time CSRF check for a submitted form.
    pub fn check_csrf(&self, submitted: &str) -> bool {
        self.csrf.as_bytes().ct_eq(submitted.as_bytes()).into()
    }
}

/// Any request to the admin UI that passed the loopback guard.
pub struct Local;

impl FromRequestParts<WebState> for Local {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &WebState,
    ) -> Result<Self, Self::Rejection> {
        if allowed(parts, state) {
            Ok(Self)
        } else {
            Err((
                StatusCode::FORBIDDEN,
                "For safety, this dashboard only opens on the computer running the bridge. To allow other devices, start it with --admin-remote.",
            )
                .into_response())
        }
    }
}

impl FromRequestParts<WebState> for Admin {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &WebState,
    ) -> Result<Self, Self::Rejection> {
        Local::from_request_parts(parts, state).await?;
        let id = cookie(parts).ok_or_else(|| Redirect::to("/admin/login").into_response())?;
        let csrf = state
            .sessions
            .get(&id)
            .ok_or_else(|| Redirect::to("/admin/login").into_response())?;
        Ok(Self { id, csrf })
    }
}

/// `Set-Cookie` value for a new session.
#[must_use]
pub fn set_cookie(id: &str, secure: bool) -> String {
    format!(
        "{COOKIE}={id}; Path=/admin; HttpOnly; SameSite=Strict; Max-Age={SESSION_SECS}{}",
        if secure { "; Secure" } else { "" }
    )
}

#[must_use]
pub fn clear_cookie() -> String {
    format!("{COOKIE}=; Path=/admin; HttpOnly; SameSite=Strict; Max-Age=0")
}
