// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admin web UI: the graphical front end (ADR 0005).

use std::sync::Arc;

use argon2::password_hash::{PasswordHasher, SaltString, rand_core::OsRng};
use argon2::{Argon2, PasswordHash, PasswordVerifier};
use axum::Router;
use pmbj_engine::Engine;
use pmbj_store::Store;

mod accounts;
mod connect;
mod dashboard;
mod html;
mod icons;
mod pending;
mod session;
mod tokens;
mod ui;
mod words;

const ADMIN_PW_KEY: &str = "admin.password";

#[derive(Clone)]
pub struct WebState {
    pub engine: Arc<Engine>,
    /// Allow the admin UI from non-loopback clients.
    pub admin_remote: bool,
    /// The server speaks TLS (cookies get `Secure`).
    pub tls: bool,
    pub(crate) sessions: Arc<session::Sessions>,
}

impl WebState {
    #[must_use]
    pub fn new(engine: Arc<Engine>, admin_remote: bool, tls: bool) -> Self {
        Self {
            engine,
            admin_remote,
            tls,
            sessions: Arc::new(session::Sessions::default()),
        }
    }
}

impl WebState {
    /// A URL path that signs the local user in once and opens `next` (an
    /// `/admin` path). Used by the desktop tray app; valid for 60 seconds.
    #[must_use]
    pub fn one_time_login_path(&self, next: &str) -> String {
        let token = self.sessions.issue_one_time();
        let next = if next.starts_with("/admin") {
            next
        } else {
            "/admin"
        };
        format!("/admin/auto/{token}?next={next}")
    }
}

/// Stores the admin UI password as an Argon2id hash.
pub fn set_admin_password(store: &Store, password: &str) -> Result<(), pmbj_store::Error> {
    if password.chars().count() < 12 {
        return Err(pmbj_store::Error::Invalid(
            "use at least 12 characters".into(),
        ));
    }
    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| pmbj_store::Error::Invalid(e.to_string()))?
        .to_string();
    store.kv_set(ADMIN_PW_KEY, hash.as_bytes())
}

pub(crate) fn check_admin_password(store: &Store, password: &str) -> bool {
    let Ok(Some(stored)) = store.kv_get(ADMIN_PW_KEY) else {
        return false;
    };
    let Ok(stored) = String::from_utf8(stored) else {
        return false;
    };
    let Ok(parsed) = PasswordHash::new(&stored) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub(crate) fn admin_password_set(store: &Store) -> bool {
    matches!(store.kv_get(ADMIN_PW_KEY), Ok(Some(_)))
}

pub fn router(state: WebState) -> Router {
    ui::routes(state)
}
