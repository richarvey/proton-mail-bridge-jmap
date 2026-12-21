// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admin UI: routes, sign-in and sign-out, static files and the certificate.

use axum::Router;
use axum::extract::{Form, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use serde::Deserialize;

use crate::html::{esc, form_page, problem, secure};
use crate::icons::Icon;
use crate::session::{Admin, Local, clear_cookie, set_cookie};
use crate::{WebState, accounts, dashboard, tokens};

#[derive(Deserialize)]
struct AutoQuery {
    #[serde(default)]
    next: String,
}

/// Redeems a desktop app sign-in link (local clients only).
async fn auto_login(
    _l: Local,
    State(st): State<WebState>,
    Path(token): Path<String>,
    axum::extract::Query(q): axum::extract::Query<AutoQuery>,
) -> Response {
    if !st.sessions.redeem_one_time(&token) {
        return problem(
            "Sign in",
            None,
            "This link was already used or has expired; each one works once. Choose “Open dashboard” from the tray menu to get a fresh one.",
            None,
            "",
        );
    }
    let (id, _) = st.sessions.create();
    // Only same-origin admin paths; anything else goes to the dashboard.
    let next =
        if q.next.starts_with("/admin") && !q.next.starts_with("//") && !q.next.contains("://") {
            q.next
        } else {
            "/admin".to_owned()
        };
    let mut r = Redirect::to(&next).into_response();
    if let Ok(v) = HeaderValue::from_str(&set_cookie(&id, st.tls)) {
        r.headers_mut().insert(header::SET_COOKIE, v);
    }
    secure(r)
}

async fn style() -> Response {
    let mut r = include_str!("../static/style.css").into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/css; charset=utf-8"),
    );
    r
}

async fn icon() -> Response {
    let mut r = include_str!("../static/icon.svg").into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml"),
    );
    r
}

async fn login_page(_l: Local, State(st): State<WebState>) -> Response {
    let body = if crate::admin_password_set(st.engine.store()) {
        format!(
            r#"<p class="lead">Enter your dashboard password to manage your accounts.</p>
<form class="card" method="post" action="/admin/login">
<label for="password">Dashboard password</label>
<input id="password" name="password" type="password" autocomplete="current-password" required aria-describedby="pw-hint">
<p id="pw-hint" class="hint">This is the password you chose for the bridge, not your Proton password.</p>
<button type="submit">{}Sign in</button>
</form>"#,
            Icon::Lock.svg()
        )
    } else {
        format!(
            r#"<p class="lead">First, choose a password to protect this dashboard.</p>
<section class="card"><p>On the computer running the bridge, open a terminal and run:</p>
<pre class="copy">{}</pre>
<p>Once that’s done, come back and reload this page.</p>
<p class="hint">Using the tray app? Choose “Open dashboard” from its menu and it signs you in without a password.</p>
<p><a class="button" href="/admin/login">{}Reload</a></p></section>"#,
            esc(&pmbj_common::cli_command("admin-password")),
            Icon::Sync.svg()
        )
    };
    form_page("Welcome", None, &body)
}

const RETRY: &str = r#"<a class="button" href="/admin/login">Try again</a>"#;

#[derive(Deserialize)]
struct LoginForm {
    password: String,
}

async fn login(_l: Local, State(st): State<WebState>, Form(f): Form<LoginForm>) -> Response {
    if st.sessions.throttled() {
        return problem(
            "Sign in",
            None,
            "There have been quite a few tries in a row, so sign-in is paused for up to five minutes. Take a short break, then try again.",
            None,
            RETRY,
        );
    }
    let store = st.engine.store().clone();
    let ok = tokio::task::spawn_blocking(move || crate::check_admin_password(&store, &f.password))
        .await
        .unwrap_or(false);
    if !ok {
        st.sessions.record_failure();
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        return problem(
            "Sign in",
            None,
            "That password didn’t match. It’s the one you chose for this dashboard, not your Proton password.",
            None,
            RETRY,
        );
    }
    let (id, _) = st.sessions.create();
    let mut r = Redirect::to("/admin").into_response();
    if let Ok(v) = HeaderValue::from_str(&set_cookie(&id, st.tls)) {
        r.headers_mut().insert(header::SET_COOKIE, v);
    }
    secure(r)
}

#[derive(Deserialize)]
pub(crate) struct CsrfForm {
    pub csrf: String,
}

async fn logout(a: Admin, State(st): State<WebState>, Form(f): Form<CsrfForm>) -> Response {
    if a.check_csrf(&f.csrf) {
        st.sessions.destroy(&a.id);
    }
    let mut r = Redirect::to("/admin/login").into_response();
    if let Ok(v) = HeaderValue::from_str(&clear_cookie()) {
        r.headers_mut().insert(header::SET_COOKIE, v);
    }
    r
}

const CERT_KEY: &str = "tls.self_signed.cert";

/// Whether there is a self-signed certificate for mail apps to trust.
pub(crate) fn has_certificate(st: &WebState) -> bool {
    matches!(st.engine.store().kv_get(CERT_KEY), Ok(Some(_)))
}

async fn cert(_a: Admin, State(st): State<WebState>) -> Response {
    match st.engine.store().kv_get(CERT_KEY) {
        Ok(Some(pem)) => {
            let mut r = pem.into_response();
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/x-pem-file"),
            );
            r.headers_mut().insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"proton-mail-bridge-jmap.pem\""),
            );
            r
        }
        _ => (StatusCode::NOT_FOUND, "no self-signed certificate in use").into_response(),
    }
}

pub fn routes(state: WebState) -> Router {
    Router::new()
        .route("/admin", get(dashboard::show))
        .route("/admin/", get(|| async { Redirect::to("/admin") }))
        .route("/admin/style.css", get(style))
        .route("/admin/icon.svg", get(icon))
        .route("/admin/login", get(login_page).post(login))
        .route("/admin/logout", post(logout))
        .route("/admin/auto/{token}", get(auto_login))
        .route("/admin/cert.pem", get(cert))
        .route("/admin/tokens/{id}/revoke", post(tokens::revoke))
        .route("/admin/tokens/{id}/reveal", post(tokens::reveal))
        .route("/admin/accounts/{id}/tokens", post(tokens::create))
        .route(
            "/admin/accounts/{id}/remove",
            post(dashboard::remove_account),
        )
        .route(
            "/admin/accounts/new",
            get(accounts::new_page).post(accounts::start),
        )
        .route(
            "/admin/accounts/step/{pid}",
            get(accounts::step_page).post(accounts::step),
        )
        .with_state(state)
}
