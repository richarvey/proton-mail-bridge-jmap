// SPDX-License-Identifier: AGPL-3.0-or-later
//! Phase 1-2 engine tests against go-proton-api's fake server.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use pmbj_engine::login::{LoginSession, LoginStep};
use pmbj_engine::{Engine, EngineConfig};
use pmbj_proton::ProtonConfig;
use pmbj_store::changes::{ChangesResult, kind};
use pmbj_store::{MasterKey, Store};
use pmbj_testkit::{FakeProton, sample_message, skip};
use secrecy::SecretString;

fn engine(fake: &FakeProton) -> Arc<Engine> {
    let store = Arc::new(Store::open_in_memory(&MasterKey::generate()).unwrap());
    Engine::new(
        store,
        EngineConfig {
            proton: ProtonConfig {
                base_url: fake.api_url.clone(),
                ..ProtonConfig::default()
            },
            poll_interval: Duration::from_millis(300),
            sync_page_size: 2,
            index_bodies: false,
            index_delay: Duration::from_millis(200),
        },
    )
}

async fn wait_for(mut f: impl FnMut() -> bool) {
    for _ in 0..100 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("condition not met in time");
}

#[tokio::test]
async fn login_sync_events_and_bodies() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("login_sync_events_and_bodies");
    };
    let user = fake.create_user("erin").await;
    let work = fake.create_label(&user, "Work", "folder").await;
    for i in 0..5 {
        let raw = sample_message(
            "bob@example.org",
            &user.email,
            &format!("Msg {i}"),
            &format!("body {i}"),
            &format!("m{i}@x"),
        );
        let labels: Vec<&str> = if i == 0 {
            vec![work.as_str()]
        } else {
            vec!["0"]
        };
        fake.import(&user, &raw, &labels, i % 2 == 0).await;
    }

    let eng = engine(&fake);
    let (_s, step) = LoginSession::start(
        eng.clone(),
        &user.username,
        SecretString::from(user.password.clone()),
        None,
        "test",
    )
    .await
    .unwrap();
    let LoginStep::Done { account, token } = step else {
        panic!("unexpected step {step:?}")
    };
    assert!(token.starts_with("pmbj_"));
    assert_eq!(
        eng.store().verify_token(&token).unwrap().as_deref(),
        Some(account.id.as_str())
    );

    eng.reconcile().await.unwrap();
    let store = eng.store().clone();
    let id = account.id.clone();
    wait_for(|| store.account(&id).map(|a| a.sync_messages).unwrap_or(false)).await;

    let mailboxes = store.mailboxes(&id).unwrap();
    let inbox = mailboxes
        .iter()
        .find(|m| m.role.as_deref() == Some("inbox"))
        .unwrap();
    let work_mb = mailboxes.iter().find(|m| m.name == "Work").unwrap();
    assert_eq!(work_mb.kind, "folder");
    let counts = store.mailbox_counts(&id).unwrap();
    assert_eq!(counts[&inbox.id].total_emails, 4);
    assert_eq!(counts[&work_mb.id].total_emails, 1);
    assert_eq!(store.identities(&id).unwrap()[0].email, user.email);

    // A new message arrives through the event loop and shows up in /changes.
    let before = store.state(&id, kind::EMAIL).unwrap();
    let pid = fake
        .import(
            &user,
            &sample_message("c@x.org", &user.email, "Late", "late body", "late@x"),
            &["0"],
            true,
        )
        .await;
    wait_for(|| store.email_by_proton(&id, &pid).ok().flatten().is_some()).await;
    let ChangesResult::Ok(ch) = store.changes(&id, kind::EMAIL, before, 100).unwrap() else {
        panic!()
    };
    assert_eq!(ch.created.len(), 1);

    // Body fetch, decrypt, rebuild, cache, index.
    let acc = eng.account(&id).await.unwrap();
    let row = store.email_by_proton(&id, &pid).unwrap().unwrap();
    let raw = pmbj_engine::body::fetch(&eng, &acc, &row).await.unwrap();
    assert!(String::from_utf8_lossy(&raw).contains("Subject: Late"));
    assert!(store.body(row.rowid).unwrap().is_some());
    let hits = store
        .query_emails(
            &id,
            Some(&pmbj_store::mail_query::Filter::Cond(Box::new(
                pmbj_store::mail_query::Condition {
                    body: Some("late body".into()),
                    ..Default::default()
                },
            ))),
            &[],
            false,
        )
        .unwrap();
    assert_eq!(hits.len(), 1);

    // A Refresh event triggers a full resync without losing anything.
    fake.refresh(&user).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        store.mailbox_counts(&id).unwrap()[&inbox.id].total_emails,
        5
    );
}

#[tokio::test]
async fn signing_in_again_replaces_the_old_connection() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("signing_in_again_replaces_the_old_connection");
    };
    let user = fake.create_user("again").await;
    let eng = engine(&fake);
    let mut connections = Vec::new();
    for _ in 0..2 {
        let (_s, step) = LoginSession::start(
            eng.clone(),
            &user.username,
            SecretString::from(user.password.clone()),
            None,
            "test",
        )
        .await
        .unwrap();
        let LoginStep::Done { account, .. } = step else {
            panic!("unexpected step {step:?}")
        };
        eng.reconcile().await.unwrap();
        connections.push(eng.account(&account.id).await.unwrap());
    }
    assert_eq!(connections[0].id, connections[1].id);
    assert!(!Arc::ptr_eq(&connections[0], &connections[1]));
}
