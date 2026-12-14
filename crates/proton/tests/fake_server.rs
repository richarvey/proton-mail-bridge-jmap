// SPDX-License-Identifier: AGPL-3.0-or-later
//! Phase 1 integration tests against go-proton-api's fake server.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pmbj_proton::{ProtonConfig, ProtonHttp, api, auth, crypto};
use pmbj_testkit::{FakeProton, sample_message, skip};
use secrecy::SecretString;

fn client(fake: &FakeProton) -> ProtonHttp {
    ProtonHttp::new(ProtonConfig {
        base_url: fake.api_url.clone(),
        ..ProtonConfig::default()
    })
    .unwrap()
}

#[tokio::test]
async fn login_unlock_and_decrypt() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("login_unlock_and_decrypt");
    };
    let user = fake.create_user("alice").await;
    let http = client(&fake);

    let out = auth::login(
        &http,
        &user.username,
        &SecretString::from(user.password.clone()),
        None,
    )
    .await
    .unwrap();
    assert!(!out.needs_totp);
    assert!(!out.two_password_mode);

    let me = api::get_user(&http).await.unwrap();
    let addrs = api::get_addresses(&http).await.unwrap();
    let salts = api::get_salts(&http).await.unwrap();
    assert_eq!(addrs[0].email, user.email);

    let key_pass =
        crypto::derive_key_passphrase(&SecretString::from(user.password.clone()), &salts, &me)
            .unwrap();
    let keys = crypto::unlock(&me, &addrs, &key_pass).unwrap();

    let id = fake
        .import(
            &user,
            &sample_message(
                "bob@example.org",
                &user.email,
                "Hello",
                "secret body",
                "m1@example.org",
            ),
            &["0"],
            true,
        )
        .await;
    let page = api::message_metadata_page(&http, 50, None).await.unwrap();
    assert!(
        page.iter()
            .any(|m| m.id == id && m.unread && m.subject == "Hello")
    );

    let msg = api::get_message(&http, &id).await.unwrap();
    let plain = keys
        .decrypt_message(&msg.meta.address_id, &msg.body)
        .unwrap();
    assert!(String::from_utf8_lossy(&plain).contains("secret body"));

    // Write path: mark read, star, and see it reflected.
    api::mark_read(&http, std::slice::from_ref(&id))
        .await
        .unwrap();
    api::label_messages(&http, "10", std::slice::from_ref(&id))
        .await
        .unwrap();
    let m = api::message_metadata_by_ids(&http, std::slice::from_ref(&id))
        .await
        .unwrap();
    assert!(!m[0].unread && m[0].starred());

    // Token refresh keeps the session usable.
    http.refresh().await.unwrap();
    api::get_user(&http).await.unwrap();

    auth::logout(&http).await.unwrap();
}

#[tokio::test]
async fn wrong_password_is_reported() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("wrong_password_is_reported");
    };
    let user = fake.create_user("carol").await;
    let http = client(&fake);
    let err = auth::login(
        &http,
        &user.username,
        &SecretString::from("nope".to_owned()),
        None,
    )
    .await
    .unwrap_err();
    // The fake server answers 401; the real API answers 422 / code 8002.
    assert!(
        matches!(
            err,
            pmbj_proton::Error::Api { status: 401, .. } | pmbj_proton::Error::WrongPassword
        ),
        "{err:?}"
    );
}

#[tokio::test]
async fn events_report_new_messages() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("events_report_new_messages");
    };
    let user = fake.create_user("dave").await;
    let http = client(&fake);
    auth::login(
        &http,
        &user.username,
        &SecretString::from(user.password.clone()),
        None,
    )
    .await
    .unwrap();
    let start = api::latest_event_id(&http).await.unwrap();
    let id = fake
        .import(
            &user,
            &sample_message("x@example.org", &user.email, "Evt", "b", "e1@example.org"),
            &["0"],
            true,
        )
        .await;
    let ev = api::get_event(&http, &start).await.unwrap();
    assert!(
        ev.messages.iter().any(|m| m.id == id && m.action == 1),
        "{ev:?}"
    );
}
