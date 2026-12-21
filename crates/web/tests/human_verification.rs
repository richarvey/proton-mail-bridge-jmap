// SPDX-License-Identifier: AGPL-3.0-or-later
//! When Proton asks for human verification, the UI hands over to Proton's own
//! page, retries once, then stops. Uses a stub, as the fake server has no such mode.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use pmbj_engine::{Engine, EngineConfig};
use pmbj_proton::ProtonConfig;
use pmbj_store::{MasterKey, Store};

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
    });
    format!("http://{addr}")
}

fn between<'a>(html: &'a str, start: &str, end: &str) -> &'a str {
    let rest = &html[html.find(start).expect(start) + start.len()..];
    &rest[..rest.find(end).expect(end)]
}

#[tokio::test]
async fn hands_over_to_proton_then_stops() {
    let proton = serve(Router::new().fallback(|| async {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            [("content-type", "application/json")],
            r#"{"Code":9001,"Error":"HV","Details":{"HumanVerificationMethods":["captcha"],"HumanVerificationToken":"tok"}}"#,
        )
    }))
    .await;
    let store = Arc::new(Store::open_in_memory(&MasterKey::generate()).unwrap());
    let engine = Engine::new(
        store,
        EngineConfig {
            proton: ProtonConfig {
                base_url: proton,
                ..ProtonConfig::default()
            },
            ..EngineConfig::default()
        },
    );
    let web = pmbj_web::WebState::new(engine, false, false);
    let base = serve(pmbj_web::router(web.clone())).await;
    let c = reqwest::Client::builder()
        .cookie_store(true)
        .build()
        .unwrap();

    let link = format!("{base}{}", web.one_time_login_path("/admin/accounts/new"));
    let html = c.get(link).send().await.unwrap().text().await.unwrap();
    let csrf = between(&html, r#"name="csrf" value=""#, "\"").to_owned();
    let html = c
        .post(format!("{base}/admin/accounts/new"))
        .form(&[
            ("csrf", csrf.as_str()),
            ("username", "someone"),
            ("password", "secret"),
            ("token_name", "laptop"),
        ])
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("A quick check from Proton"), "{html}");
    assert!(html.contains("https://verify.proton.me/?methods=captcha&amp;token=tok"));

    let step = between(&html, r#"action="/admin/accounts/step/"#, "\"").to_owned();
    let html = c
        .post(format!("{base}/admin/accounts/step/{step}"))
        .form(&[("csrf", csrf.as_str()), ("value", "done")])
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("still asking for its verification"), "{html}");
    assert!(!html.contains("verify.proton.me"));
}
