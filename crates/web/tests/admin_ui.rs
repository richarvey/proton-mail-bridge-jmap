// SPDX-License-Identifier: AGPL-3.0-or-later
//! The admin web UI end to end: sign-in, CSRF, adding a Proton account
//! (fake server), tokens, and the security headers.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use pmbj_engine::{Engine, EngineConfig};
use pmbj_proton::ProtonConfig;
use pmbj_store::{MasterKey, Store};
use pmbj_testkit::{FakeProton, skip};

fn find_csrf(html: &str) -> String {
    let i = html.find(r#"name="csrf" value=""#).expect("csrf field");
    let rest = &html[i + 19..];
    rest[..rest.find('"').unwrap()].to_owned()
}

#[tokio::test]
async fn admin_flow() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("admin_flow");
    };
    let store = Arc::new(Store::open_in_memory(&MasterKey::generate()).unwrap());
    pmbj_web::set_admin_password(&store, "correct horse battery").unwrap();
    let engine = Engine::new(
        store.clone(),
        EngineConfig {
            proton: ProtonConfig {
                base_url: fake.api_url.clone(),
                ..ProtonConfig::default()
            },
            poll_interval: Duration::from_millis(500),
            index_bodies: false,
            ..EngineConfig::default()
        },
    );
    let web = pmbj_web::WebState::new(engine.clone(), false, false);
    let app = pmbj_web::router(web.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
    });
    let base = format!("http://{addr}");
    let c = reqwest::Client::builder()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .unwrap();

    // Unauthenticated: redirected to sign-in; security headers present.
    let r = c.get(format!("{base}/admin")).send().await.unwrap();
    assert!(r.url().path().ends_with("/admin/login"));
    let csp = r
        .headers()
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert!(csp.contains("default-src 'none'") && csp.contains("frame-ancestors 'none'"));
    let page = r.text().await.unwrap();
    assert!(page.contains(r#"<html lang="en">"#) && page.contains("Skip to main content"));

    // Wrong password, then right.
    let r = c
        .post(format!("{base}/admin/login"))
        .form(&[("password", "nope")])
        .send()
        .await
        .unwrap();
    assert!(r.text().await.unwrap().contains("didn’t match"));
    let r = c
        .post(format!("{base}/admin/login"))
        .form(&[("password", "correct horse battery")])
        .send()
        .await
        .unwrap();
    let html = r.text().await.unwrap();
    assert!(html.contains("No accounts yet"), "{html}");
    let token = find_csrf(&html);

    // CSRF is enforced.
    let r = c
        .post(format!("{base}/admin/accounts/new"))
        .form(&[
            ("csrf", "bad"),
            ("username", "x"),
            ("password", "y"),
            ("token_name", "t"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 403);

    // Add a Proton account through the form.
    let user = fake.create_user("ui").await;
    let r = c
        .post(format!("{base}/admin/accounts/new"))
        .form(&[
            ("csrf", token.as_str()),
            ("username", user.username.as_str()),
            ("password", user.password.as_str()),
            ("token_name", "laptop"),
        ])
        .send()
        .await
        .unwrap();
    let html = r.text().await.unwrap();
    assert!(
        html.contains("Connect your mail app") && html.contains("pmbj_"),
        "{html}"
    );
    assert!(html.contains("jmap+oauthbearer://"));

    // Dashboard lists the account and its token; create and revoke another.
    let html = c
        .get(format!("{base}/admin"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains(&user.email) && html.contains("laptop"));
    let account = store.account_by_email(&user.email).unwrap().unwrap();
    let r = c
        .post(format!("{base}/admin/accounts/{}/tokens", account.id))
        .form(&[
            ("csrf", token.as_str()),
            ("name", "phone"),
            ("expires", "30"),
        ])
        .send()
        .await
        .unwrap();
    assert!(r.text().await.unwrap().contains("pmbj_"));
    let phone = store
        .tokens(Some(&account.id))
        .unwrap()
        .into_iter()
        .find(|t| t.name == "phone")
        .unwrap();
    assert!(phone.expires_at.is_some());

    // The token is absent from the dashboard until asked for, with a valid form.
    let secret = store.reveal_token(&phone.id).unwrap().unwrap();
    let url = format!("{base}/admin/tokens/{}/reveal", phone.id);
    let dash = c.get(format!("{base}/admin")).send().await.unwrap();
    let dash = dash.text().await.unwrap();
    assert!(dash.contains("Show token") && !dash.contains("pmbj_"));
    let bad = c.post(&url).form(&[("csrf", "bad")]).send().await.unwrap();
    assert_eq!(bad.status().as_u16(), 403);
    assert!(!bad.text().await.unwrap().contains(&secret));
    let shown = c
        .post(&url)
        .form(&[("csrf", token.as_str())])
        .send()
        .await
        .unwrap();
    let shown = shown.text().await.unwrap();
    assert!(shown.contains("Hide token"));
    assert_eq!(shown.matches("pmbj_").count(), 1);
    assert!(shown.contains(&secret));
    c.post(format!("{base}/admin/tokens/{}/revoke", phone.id))
        .form(&[("csrf", token.as_str())])
        .send()
        .await
        .unwrap();
    assert!(
        store
            .tokens(Some(&account.id))
            .unwrap()
            .iter()
            .any(|t| t.name == "phone" && t.revoked)
    );

    // Desktop sign-in links: work once, only for /admin targets.
    let fresh = reqwest::Client::builder()
        .cookie_store(true)
        .build()
        .unwrap();
    let link = format!("{base}{}", web.one_time_login_path("/admin/accounts/new"));
    let r = fresh.get(&link).send().await.unwrap();
    assert!(
        r.url().path().ends_with("/admin/accounts/new"),
        "{}",
        r.url()
    );
    let r = reqwest::get(&link).await.unwrap();
    assert!(r.text().await.unwrap().contains("already used"));
    let evil = format!("{base}{}", web.one_time_login_path("https://evil.example/"));
    let r = reqwest::Client::builder()
        .cookie_store(true)
        .build()
        .unwrap()
        .get(&evil)
        .send()
        .await
        .unwrap();
    assert_eq!(r.url().path(), "/admin");

    // Sign out ends the session.
    c.post(format!("{base}/admin/logout"))
        .form(&[("csrf", token.as_str())])
        .send()
        .await
        .unwrap();
    let r = c.get(format!("{base}/admin")).send().await.unwrap();
    assert!(r.url().path().ends_with("/admin/login"));
}
