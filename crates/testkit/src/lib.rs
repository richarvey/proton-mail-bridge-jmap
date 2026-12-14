// SPDX-License-Identifier: AGPL-3.0-or-later
//! Helpers for integration tests against the fake Proton server
//! (`tests/fake-proton`, run with `docker compose -f tests/fake-proton/compose.yaml up -d`).
//!
//! Tests call [`FakeProton::from_env`] and skip themselves when it returns `None`,
//! so `cargo test` still passes on machines without Docker.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use base64::Engine as _;
use serde_json::{Value, json};

/// Environment variable naming the fake Proton API, e.g. `http://127.0.0.1:18080`.
pub const ENV_API: &str = "PMBJ_FAKE_PROTON_API";
/// Environment variable naming its control API, e.g. `http://127.0.0.1:18081`.
pub const ENV_CONTROL: &str = "PMBJ_FAKE_PROTON_CONTROL";

pub struct FakeProton {
    pub api_url: String,
    pub control_url: String,
    http: reqwest::Client,
}

#[derive(Debug, Clone)]
pub struct FakeUser {
    pub username: String,
    pub password: String,
    pub user_id: String,
    pub address_id: String,
    pub email: String,
}

impl FakeProton {
    /// Returns `None` (and prints why) when the fake server is not configured.
    pub fn from_env() -> Option<Self> {
        let api = std::env::var(ENV_API).ok()?;
        let control = std::env::var(ENV_CONTROL).ok()?;
        let _ = rustls_provider();
        Some(Self {
            api_url: api,
            control_url: control,
            http: reqwest::Client::new(),
        })
    }

    async fn post(&self, path: &str, body: Value) -> Value {
        let res = self
            .http
            .post(format!("{}{path}", self.control_url))
            .json(&body)
            .send()
            .await
            .expect("control API reachable");
        let status = res.status();
        let v: Value = res.json().await.expect("control API returns JSON");
        assert!(status.is_success(), "control {path} failed: {v}");
        v
    }

    /// Creates a user with a unique name (the fake server does not reject duplicates).
    pub async fn create_user(&self, prefix: &str) -> FakeUser {
        let username = format!("{prefix}{}", rand::random::<u32>());
        let password = "correct horse battery staple".to_owned();
        let v = self
            .post(
                "/users",
                json!({ "username": username, "password": password }),
            )
            .await;
        FakeUser {
            username,
            password,
            user_id: v["user_id"].as_str().unwrap_or_default().to_owned(),
            address_id: v["address_id"].as_str().unwrap_or_default().to_owned(),
            email: v["email"].as_str().unwrap_or_default().to_owned(),
        }
    }

    pub async fn create_address(&self, user: &FakeUser, email: &str) -> String {
        let v = self
            .post(
                "/addresses",
                json!({ "user_id": user.user_id, "email": email, "password": user.password }),
            )
            .await;
        v["address_id"].as_str().unwrap_or_default().to_owned()
    }

    /// `kind` is `folder` or `label`.
    pub async fn create_label(&self, user: &FakeUser, name: &str, kind: &str) -> String {
        let v = self
            .post(
                "/labels",
                json!({ "user_id": user.user_id, "name": name, "type": kind }),
            )
            .await;
        v["label_id"].as_str().unwrap_or_default().to_owned()
    }

    /// Imports an RFC 5322 message; returns its Proton id.
    pub async fn import(
        &self,
        user: &FakeUser,
        rfc822: &str,
        label_ids: &[&str],
        unread: bool,
    ) -> String {
        let v = self
            .post(
                "/import",
                json!({
                    "username": user.username,
                    "password": user.password,
                    "label_ids": label_ids,
                    "unread": unread,
                    "flags": "received",
                    "rfc822_base64": base64::engine::general_purpose::STANDARD.encode(rfc822),
                }),
            )
            .await;
        v["message_id"].as_str().unwrap_or_default().to_owned()
    }

    pub async fn refresh(&self, user: &FakeUser) {
        self.post("/refresh", json!({ "user_id": user.user_id }))
            .await;
    }

    pub async fn config(&self, cfg: Value) {
        self.post("/config", cfg).await;
    }
}

fn rustls_provider() -> bool {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_ok()
}

/// A simple text message.
#[must_use]
pub fn sample_message(from: &str, to: &str, subject: &str, body: &str, message_id: &str) -> String {
    format!(
        "From: Sender <{from}>\r\nTo: <{to}>\r\nSubject: {subject}\r\nMessage-ID: <{message_id}>\r\n\
         Date: Mon, 14 Dec 2026 10:00:00 +0000\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
}

/// Prints a skip notice; tests `return` right after.
pub fn skip(test: &str) {
    eprintln!("skipping {test}: set {ENV_API} and {ENV_CONTROL} (see tests/fake-proton/README.md)");
}
