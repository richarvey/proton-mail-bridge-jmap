// SPDX-License-Identifier: AGPL-3.0-or-later
//! Shared test harness: fake Proton -> engine -> JMAP server on a random port.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use pmbj_engine::login::{LoginSession, LoginStep};
use pmbj_engine::{Engine, EngineConfig};
use pmbj_jmap::{AppState, Limits};
use pmbj_proton::ProtonConfig;
use pmbj_store::{MasterKey, Store};
use pmbj_testkit::{FakeProton, FakeUser, sample_message};
use secrecy::SecretString;
use serde_json::Value;

pub struct Harness {
    pub engine: Arc<Engine>,
    pub addr: SocketAddr,
    pub token: String,
    pub account_id: String,
    pub user: FakeUser,
    pub fake: FakeProton,
}

pub async fn harness(fake: FakeProton, prefix: &str, messages: usize) -> Harness {
    harness_with(fake, prefix, messages, false).await
}

pub async fn harness_with(
    fake: FakeProton,
    prefix: &str,
    messages: usize,
    index_bodies: bool,
) -> Harness {
    let user = fake.create_user(prefix).await;
    for i in 0..messages {
        let raw = sample_message(
            "bob@example.org",
            &user.email,
            &format!("Hello {i}"),
            &format!("body number {i}"),
            &format!("h{i}@x"),
        );
        fake.import(&user, &raw, &["0"], true).await;
    }
    let store = Arc::new(Store::open_in_memory(&MasterKey::generate()).unwrap());
    let engine = Engine::new(
        store,
        EngineConfig {
            proton: ProtonConfig {
                base_url: fake.api_url.clone(),
                ..ProtonConfig::default()
            },
            poll_interval: Duration::from_millis(300),
            sync_page_size: 50,
            index_bodies,
            index_delay: Duration::from_millis(200),
        },
    );
    let (_s, step) = LoginSession::start(
        engine.clone(),
        &user.username,
        SecretString::from(user.password.clone()),
        None,
        "e2e",
    )
    .await
    .unwrap();
    let LoginStep::Done { account, token } = step else {
        panic!("unexpected {step:?}")
    };
    engine.reconcile().await.unwrap();
    for _ in 0..100 {
        if engine.store().account(&account.id).unwrap().sync_messages {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let app = pmbj_jmap::router(AppState {
        engine: engine.clone(),
        limits: Limits::default(),
        public_url: None,
        tls: false,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });
    Harness {
        engine,
        addr,
        token,
        account_id: account.id.clone(),
        user,
        fake,
    }
}

pub async fn raw(h: &Harness, body: Value) -> (u16, Value) {
    let res = reqwest::Client::new()
        .post(format!("http://{}/jmap/api", h.addr))
        .bearer_auth(&h.token)
        .json(&body)
        .send()
        .await
        .unwrap();
    (res.status().as_u16(), res.json().await.unwrap())
}

pub const USING: &[&str] = &[
    "urn:ietf:params:jmap:core",
    "urn:ietf:params:jmap:mail",
    "urn:ietf:params:jmap:submission",
];

/// Sends method calls and returns the methodResponses array.
pub async fn call(h: &Harness, calls: Value) -> Vec<Value> {
    let (status, v) = raw(
        h,
        serde_json::json!({ "using": USING, "methodCalls": calls }),
    )
    .await;
    assert_eq!(status, 200, "{v}");
    v["methodResponses"].as_array().cloned().unwrap_or_default()
}

/// Mailbox id with the given role or name.
pub async fn mailbox(h: &Harness, role_or_name: &str) -> String {
    let r = call(
        h,
        serde_json::json!([["Mailbox/get", {"accountId": h.account_id}, "0"]]),
    )
    .await;
    r[0][1]["list"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == role_or_name || m["name"] == role_or_name)
        .and_then(|m| m["id"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| panic!("no mailbox {role_or_name}"))
}

/// Ids of emails in a mailbox, newest first.
pub async fn emails_in(h: &Harness, mailbox_id: &str) -> Vec<String> {
    let r = call(h, serde_json::json!([["Email/query", {"accountId": h.account_id, "filter": {"inMailbox": mailbox_id}}, "0"]])).await;
    r[0][1]["ids"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}
