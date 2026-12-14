// SPDX-License-Identifier: AGPL-3.0-or-later
//! End-to-end: fake Proton → engine → JMAP server, driven by Stalwart's jmap-client
//! and by raw JSON for error cases.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use jmap_client::client::{Client, Credentials};
use jmap_client::email;
use jmap_client::mailbox::Role;
use pmbj_engine::login::{LoginSession, LoginStep};
use pmbj_engine::{Engine, EngineConfig};
use pmbj_jmap::{AppState, Limits};
use pmbj_proton::ProtonConfig;
use pmbj_store::{MasterKey, Store};
use pmbj_testkit::{FakeProton, FakeUser, sample_message, skip};
use secrecy::SecretString;
use serde_json::{Value, json};

pub struct Harness {
    pub engine: Arc<Engine>,
    pub addr: SocketAddr,
    pub token: String,
    pub account_id: String,
    pub user: FakeUser,
    pub fake: FakeProton,
}

pub async fn harness(fake: FakeProton, prefix: &str, messages: usize) -> Harness {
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
            index_bodies: false,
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

#[tokio::test]
async fn read_path_with_jmap_client() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("read_path_with_jmap_client");
    };
    let h = harness(fake, "jm", 3).await;
    let client = Client::new()
        .credentials(Credentials::bearer(h.token.clone()))
        .connect(&format!("http://{}", h.addr))
        .await
        .unwrap();
    assert_eq!(client.default_account_id(), h.account_id);

    // Mailboxes.
    let mut req = client.build();
    req.get_mailbox();
    let mut mailboxes = req.send_get_mailbox().await.unwrap().take_list();
    let inbox = mailboxes
        .iter_mut()
        .find(|m| m.role() == Role::Inbox)
        .unwrap();
    assert_eq!(inbox.total_emails(), 3);
    let inbox_id = inbox.id().unwrap().to_owned();

    // Query + get with bodies.
    let ids = client
        .email_query(
            Some(email::query::Filter::in_mailbox(&inbox_id)),
            Some([email::query::Comparator::received_at()]),
        )
        .await
        .unwrap()
        .take_ids();
    assert_eq!(ids.len(), 3);
    let mut req = client.build();
    req.get_email()
        .ids([ids[0].as_str()])
        .properties([
            email::Property::Subject,
            email::Property::Preview,
            email::Property::Keywords,
            email::Property::ThreadId,
            email::Property::TextBody,
            email::Property::BodyValues,
        ])
        .arguments()
        .fetch_text_body_values(true);
    let e = req
        .send_get_email()
        .await
        .unwrap()
        .take_list()
        .pop()
        .unwrap();
    assert!(e.subject().unwrap().starts_with("Hello"));
    assert!(e.keywords().is_empty(), "imported unread, so no $seen");
    let part_id = e.text_body().unwrap()[0].part_id().unwrap().to_owned();
    assert!(
        e.body_value(&part_id)
            .unwrap()
            .value()
            .contains("body number")
    );
    assert!(e.preview().unwrap().contains("body number"));

    // Thread.
    let thread = client
        .thread_get(e.thread_id().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert!(thread.email_ids().contains(&e.id().unwrap().to_owned()));

    // Warm client: /changes after a new message.
    let state = client
        .email_changes("s0", None)
        .await
        .unwrap()
        .new_state()
        .to_owned();
    let raw_msg = sample_message("z@example.org", &h.user.email, "Newer", "fresh", "new@x");
    h.fake.import(&h.user, &raw_msg, &["0"], true).await;
    let mut created = Vec::new();
    for _ in 0..50 {
        let ch = client.email_changes(state.clone(), None).await.unwrap();
        if !ch.created().is_empty() {
            created = ch.created().to_vec();
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(created.len(), 1);
}

#[tokio::test]
async fn protocol_errors_and_back_references() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("protocol_errors_and_back_references");
    };
    let h = harness(fake, "pe", 2).await;
    let core = "urn:ietf:params:jmap:core";
    let mail = "urn:ietf:params:jmap:mail";

    let (s, v) = raw(
        &h,
        json!({ "using": [core, "urn:example:nope"], "methodCalls": [] }),
    )
    .await;
    assert_eq!(s, 400);
    assert_eq!(v["type"], "urn:ietf:params:jmap:error:unknownCapability");

    let (_, v) = raw(&h, json!({ "using": [core], "methodCalls": [["Mailbox/get", {"accountId": h.account_id}, "0"]] })).await;
    assert_eq!(v["methodResponses"][0][0], "error");
    assert_eq!(v["methodResponses"][0][1]["type"], "unknownMethod");

    let (_, v) = raw(&h, json!({ "using": [core, mail], "methodCalls": [
        ["Email/query", {"accountId": h.account_id, "sort": [{"property": "receivedAt", "isAscending": false}]}, "q"],
        ["Email/get", {"accountId": h.account_id, "#ids": {"resultOf": "q", "name": "Email/query", "path": "/ids"}, "properties": ["subject"]}, "g"],
        ["Email/get", {"accountId": h.account_id, "#ids": {"resultOf": "zz", "name": "Email/query", "path": "/ids"}}, "bad"],
        ["Email/changes", {"accountId": h.account_id, "sinceState": "garbage"}, "c"],
        ["Mailbox/get", {"accountId": "someone-else"}, "m"]
    ]})).await;
    let r = &v["methodResponses"];
    assert_eq!(r[1][1]["list"].as_array().unwrap().len(), 2);
    assert_eq!(r[2][1]["type"], "invalidResultReference");
    assert_eq!(r[3][1]["type"], "cannotCalculateChanges");
    assert_eq!(r[4][1]["type"], "accountNotFound");

    let res = reqwest::Client::new()
        .get(format!("http://{}/.well-known/jmap", h.addr))
        .bearer_auth("pmbj_wrong")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 401);
}
