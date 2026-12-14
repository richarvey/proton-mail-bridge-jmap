// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admin UI: sign-in, dashboard, tokens, account removal and certificate download.

use axum::Router;
use axum::extract::{Form, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::html::{csrf, esc, page, secure};
use crate::session::{Admin, Local, clear_cookie, set_cookie};
use crate::{WebState, accounts};

fn when(t: Option<i64>) -> String {
    t.and_then(|t| DateTime::<Utc>::from_timestamp(t, 0))
        .map_or_else(
            || "never".to_owned(),
            |d| d.format("%Y-%m-%d %H:%M UTC").to_string(),
        )
}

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
        return page(
            "Sign in",
            None,
            r#"<p class="error" role="alert">Error: this sign-in link has expired or was already used. Open the dashboard again from the tray menu.</p>"#,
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

async fn login_page(_l: Local, State(st): State<WebState>) -> Response {
    let body = if crate::admin_password_set(st.engine.store()) {
        r#"<form method="post" action="/admin/login">
<label for="password">Admin password</label>
<input id="password" name="password" type="password" autocomplete="current-password" required>
<button type="submit">Sign in</button>
</form>"#
            .to_owned()
    } else {
        format!(
            r#"<p class="error" role="alert">No admin password is set yet. On this machine run:</p><pre>{} admin-password</pre><p>then reload this page.</p>"#,
            pmbj_common::APP_NAME
        )
    };
    page("Sign in", None, &body)
}

#[derive(Deserialize)]
struct LoginForm {
    password: String,
}

async fn login(_l: Local, State(st): State<WebState>, Form(f): Form<LoginForm>) -> Response {
    if st.sessions.throttled() {
        return page(
            "Sign in",
            None,
            r#"<p class="error" role="alert">Too many failed attempts. Wait a few minutes and try again.</p>"#,
        );
    }
    let store = st.engine.store().clone();
    let ok = tokio::task::spawn_blocking(move || crate::check_admin_password(&store, &f.password))
        .await
        .unwrap_or(false);
    if !ok {
        st.sessions.record_failure();
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        return page(
            "Sign in",
            None,
            r#"<p class="error" role="alert">Error: that password is not correct.</p><p><a href="/admin/login">Try again</a></p>"#,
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

async fn dashboard(a: Admin, State(st): State<WebState>) -> Response {
    let store = st.engine.store();
    let mut body = String::from(
        r#"<p>Each Proton account you add gets its own client tokens, like the official Bridge's per-account password.
Proton's end-to-end encryption ends at this service: anyone holding a token can read that account's mail.</p>
<p><a class="button" href="/admin/accounts/new">Add a Proton account</a>
<a class="button" href="/admin/cert.pem">Download TLS certificate</a></p>"#,
    );
    let accounts = store.accounts().unwrap_or_default();
    if accounts.is_empty() {
        body.push_str("<p>No accounts yet.</p>");
    }
    for acc in accounts {
        let counts = store.mailbox_counts(&acc.id).unwrap_or_default();
        let total = store
            .mailboxes(&acc.id)
            .unwrap_or_default()
            .iter()
            .find(|m| m.role.as_deref() == Some("all"))
            .and_then(|m| counts.get(&m.id))
            .map_or(0, |c| c.total_emails);
        let status = if acc.status_detail.is_empty() {
            esc(&acc.status)
        } else {
            format!("{} – {}", esc(&acc.status), esc(&acc.status_detail))
        };
        body.push_str(&format!(
            r#"<section class="card" aria-labelledby="acc-{id}">
<h3 id="acc-{id}">{email}</h3>
<dl>
<dt>Status</dt><dd>{status}</dd>
<dt>Sync</dt><dd>{sync}; {total} messages; last event {ev}</dd>
<dt>Account id</dt><dd><code>{id}</code></dd>
</dl>
<h4>Client tokens</h4>"#,
            id = esc(&acc.id),
            email = esc(&acc.email),
            sync = if acc.sync_messages {
                "complete"
            } else {
                "in progress"
            },
            ev = when(acc.last_event_at),
        ));
        let tokens = store.tokens(Some(&acc.id)).unwrap_or_default();
        if tokens.iter().any(|t| !t.revoked) {
            body.push_str(r#"<table><thead><tr><th scope="col">Name</th><th scope="col">Created</th><th scope="col">Last used</th><th scope="col">Expires</th><th scope="col"><span class="skip">Actions</span></th></tr></thead><tbody>"#);
            for t in tokens.iter().filter(|t| !t.revoked) {
                body.push_str(&format!(
                    r#"<tr><td>{n}</td><td>{c}</td><td>{u}</td><td>{e}</td><td><form method="post" action="/admin/tokens/{id}/revoke">{csrf}<button class="danger" type="submit" aria-label="Revoke token {n}">Revoke</button></form></td></tr>"#,
                    n = esc(&t.name), c = when(Some(t.created_at)), u = when(t.last_used), e = when(t.expires_at), id = esc(&t.id), csrf = csrf(&a.csrf)
                ));
            }
            body.push_str("</tbody></table>");
        } else {
            body.push_str("<p>No active tokens.</p>");
        }
        body.push_str(&format!(
            r#"<form method="post" action="/admin/accounts/{id}/tokens">{csrf}
<label for="tn-{id}">New token name (device)</label>
<input id="tn-{id}" name="name" type="text" required maxlength="100">
<label for="te-{id}">Expires after (days, optional)</label>
<input id="te-{id}" name="expires" type="number" min="1" max="3650">
<button type="submit">Create token</button>
</form>
<form method="post" action="/admin/accounts/{id}/remove">{csrf}
<label><input type="checkbox" name="confirm" value="yes" required> Remove {email}, log out of Proton and delete its local data</label>
<button class="danger" type="submit">Remove account</button>
</form>
</section>"#,
            id = esc(&acc.id), csrf = csrf(&a.csrf), email = esc(&acc.email)
        ));
    }
    page("Accounts", Some(&a.csrf), &body)
}

#[derive(Deserialize)]
struct TokenForm {
    csrf: String,
    name: String,
    #[serde(default)]
    expires: String,
}

async fn create_token(
    a: Admin,
    State(st): State<WebState>,
    Path(id): Path<String>,
    Form(f): Form<TokenForm>,
) -> Response {
    if !a.check_csrf(&f.csrf) {
        return (StatusCode::FORBIDDEN, "bad form token").into_response();
    }
    let expires = f.expires.trim().parse::<u32>().ok();
    match st.engine.store().create_token(&id, &f.name, expires) {
        Ok((_, token)) => accounts::credentials_page(&a, &st, &id, &token),
        Err(e) => page(
            "Create token",
            Some(&a.csrf),
            &format!(
                r#"<p class="error" role="alert">Error: {}</p><p><a href="/admin">Back</a></p>"#,
                esc(&e.to_string())
            ),
        ),
    }
}

async fn revoke_token(
    a: Admin,
    State(st): State<WebState>,
    Path(id): Path<String>,
    Form(f): Form<CsrfForm>,
) -> Response {
    if !a.check_csrf(&f.csrf) {
        return (StatusCode::FORBIDDEN, "bad form token").into_response();
    }
    let _ = st.engine.store().revoke_token(&id);
    Redirect::to("/admin").into_response()
}

#[derive(Deserialize)]
struct RemoveForm {
    csrf: String,
    #[serde(default)]
    confirm: String,
}

async fn remove_account(
    a: Admin,
    State(st): State<WebState>,
    Path(id): Path<String>,
    Form(f): Form<RemoveForm>,
) -> Response {
    if !a.check_csrf(&f.csrf) || f.confirm != "yes" {
        return (StatusCode::FORBIDDEN, "confirmation required").into_response();
    }
    match st.engine.remove_account(&id).await {
        Ok(()) => Redirect::to("/admin").into_response(),
        Err(e) => page(
            "Remove account",
            Some(&a.csrf),
            &format!(
                r#"<p class="error" role="alert">Error: {}</p>"#,
                esc(&e.to_string())
            ),
        ),
    }
}

async fn cert(_a: Admin, State(st): State<WebState>) -> Response {
    match st.engine.store().kv_get("tls.self_signed.cert") {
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
        .route("/admin", get(dashboard))
        .route("/admin/", get(|| async { Redirect::to("/admin") }))
        .route("/admin/style.css", get(style))
        .route("/admin/login", get(login_page).post(login))
        .route("/admin/logout", post(logout))
        .route("/admin/auto/{token}", get(auto_login))
        .route("/admin/cert.pem", get(cert))
        .route("/admin/tokens/{id}/revoke", post(revoke_token))
        .route("/admin/accounts/{id}/tokens", post(create_token))
        .route("/admin/accounts/{id}/remove", post(remove_account))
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
