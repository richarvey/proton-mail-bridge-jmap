// SPDX-License-Identifier: AGPL-3.0-or-later
//! The add-account flow: Proton password, then TOTP / mailbox password /
//! human verification as Proton asks, then the client credentials.

use axum::extract::{Form, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use pmbj_engine::login::{LoginSession, LoginStep};
use secrecy::SecretString;
use serde::Deserialize;

use crate::WebState;
use crate::html::{csrf, esc, page};
use crate::pending::{Pending, Step};
use crate::session::Admin;

const PENDING_SECS: i64 = 15 * 60;

fn error_page(a: &Admin, msg: &str) -> Response {
    page(
        "Add a Proton account",
        Some(&a.csrf),
        &format!(
            r#"<p class="error" role="alert">Error: {}</p><p><a href="/admin/accounts/new">Start again</a> · <a href="/admin">Back to accounts</a></p>"#,
            esc(msg)
        ),
    )
}

pub async fn new_page(a: Admin) -> Response {
    let body = format!(
        r#"<p>Sign in with the Proton account's own credentials. This program identifies itself to Proton as
<code>{appver}</code>; it never impersonates an official Proton app.</p>
<form method="post" action="/admin/accounts/new">{csrf}
<label for="username">Proton username or email</label>
<input id="username" name="username" type="text" autocomplete="username" required>
<label for="password">Proton password</label>
<input id="password" name="password" type="password" autocomplete="current-password" required>
<label for="token_name">Name for the first client token</label>
<input id="token_name" name="token_name" type="text" value="default" required maxlength="100" aria-describedby="tn-hint">
<p id="tn-hint" class="hint">For example the device or mail client that will use it.</p>
<button type="submit">Continue</button>
</form>"#,
        appver = esc(&pmbj_common::default_app_version()),
        csrf = csrf(&a.csrf),
    );
    page("Add a Proton account", Some(&a.csrf), &body)
}

#[derive(Deserialize)]
pub struct StartForm {
    csrf: String,
    username: String,
    password: String,
    token_name: String,
}

fn new_pending_id() -> String {
    (0..16)
        .map(|_| format!("{:02x}", rand::random::<u8>()))
        .collect()
}

/// Runs a login step result into either the credentials page or the next form.
async fn advance(
    a: &Admin,
    st: &WebState,
    mut p: Pending,
    result: pmbj_engine::Result<LoginStep>,
) -> Response {
    match result {
        Ok(LoginStep::Done { account, token }) => {
            let _ = st.engine.reconcile().await;
            credentials_page(a, st, &account.id, &token)
        }
        Ok(LoginStep::NeedTotp) => {
            p.step = Step::Totp;
            park(a, st, p)
        }
        Ok(LoginStep::NeedMailboxPassword) => {
            p.step = Step::MailboxPassword;
            park(a, st, p)
        }
        Err(pmbj_engine::Error::Proton(pmbj_proton::Error::HumanVerification(hv)))
            if !p.hv_retried =>
        {
            p.step = Step::HumanVerification(hv);
            p.session = None;
            park(a, st, p)
        }
        Err(pmbj_engine::Error::Proton(pmbj_proton::Error::HumanVerification(_))) => error_page(
            a,
            "Proton still requires human verification; stopping. Try again later.",
        ),
        Err(e) => error_page(a, &e.to_string()),
    }
}

fn park(a: &Admin, st: &WebState, p: Pending) -> Response {
    let id = new_pending_id();
    let mut m = match st.sessions.pending.lock() {
        Ok(m) => m,
        Err(poisoned) => poisoned.into_inner(),
    };
    let t = pmbj_store::now();
    m.retain(|_, v| v.created > t - PENDING_SECS);
    m.insert(id.clone(), p);
    drop(m);
    let _ = a;
    Redirect::to(&format!("/admin/accounts/step/{id}")).into_response()
}

fn take(a: &Admin, st: &WebState, pid: &str) -> Option<Pending> {
    let mut m = match st.sessions.pending.lock() {
        Ok(m) => m,
        Err(poisoned) => poisoned.into_inner(),
    };
    match m.get(pid) {
        Some(p) if p.owner == a.id && p.created > pmbj_store::now() - PENDING_SECS => m.remove(pid),
        _ => None,
    }
}

pub async fn start(a: Admin, State(st): State<WebState>, Form(f): Form<StartForm>) -> Response {
    if !a.check_csrf(&f.csrf) {
        return (StatusCode::FORBIDDEN, "bad form token").into_response();
    }
    let password = SecretString::from(f.password);
    let p = Pending {
        owner: a.id.clone(),
        created: pmbj_store::now(),
        step: Step::Totp,
        session: None,
        username: f.username.trim().to_owned(),
        password: password.clone(),
        token_name: f.token_name.trim().to_owned(),
        hv_retried: false,
    };
    let res = LoginSession::start(
        st.engine.clone(),
        &p.username,
        password,
        None,
        &p.token_name,
    )
    .await;
    match res {
        Ok((session, step)) => {
            let p = Pending {
                session: Some(session),
                ..p
            };
            advance(&a, &st, p, Ok(step)).await
        }
        Err(e) => advance(&a, &st, p, Err(e)).await,
    }
}

pub async fn step_page(a: Admin, State(st): State<WebState>, Path(pid): Path<String>) -> Response {
    let Some(p) = take(&a, &st, &pid) else {
        return error_page(&a, "this sign-in has expired");
    };
    let form = |inner: &str| {
        format!(
            r#"<form method="post" action="/admin/accounts/step/{}">{}{inner}</form>"#,
            esc(&pid),
            csrf(&a.csrf)
        )
    };
    let body = match &p.step {
        Step::Totp => form(
            r#"<label for="code">Two-factor code</label>
<input id="code" name="value" type="text" inputmode="numeric" autocomplete="one-time-code" required>
<button type="submit">Verify</button>"#,
        ),
        Step::MailboxPassword => form(
            r#"<p>This account uses a separate mailbox password to unlock its keys.</p>
<label for="mbp">Mailbox password</label>
<input id="mbp" name="value" type="password" autocomplete="current-password" required>
<button type="submit">Unlock</button>"#,
        ),
        Step::HumanVerification(hv) => format!(
            r#"<p>Proton is asking for human verification ({methods}). This program will not attempt it for you.</p>
<p><a href="{url}" target="_blank" rel="noopener noreferrer">Open Proton's verification page (opens in a new tab)</a> and complete it there.</p>
{form}"#,
            methods = esc(&hv.human_verification_methods.join(", ")),
            url = esc(&hv.verify_url()),
            form = form(
                r#"<input type="hidden" name="value" value="done"><button type="submit">I have completed verification</button>"#
            ),
        ),
    };
    // Put it back for the POST.
    if let Ok(mut m) = st.sessions.pending.lock() {
        m.insert(pid, p);
    }
    page("Add a Proton account", Some(&a.csrf), &body)
}

#[derive(Deserialize)]
pub struct StepForm {
    csrf: String,
    value: String,
}

pub async fn step(
    a: Admin,
    State(st): State<WebState>,
    Path(pid): Path<String>,
    Form(f): Form<StepForm>,
) -> Response {
    if !a.check_csrf(&f.csrf) {
        return (StatusCode::FORBIDDEN, "bad form token").into_response();
    }
    let Some(mut p) = take(&a, &st, &pid) else {
        return error_page(&a, "this sign-in has expired");
    };
    match std::mem::replace(&mut p.step, Step::Totp) {
        Step::Totp => {
            let Some(mut s) = p.session.take() else {
                return error_page(&a, "sign-in state lost");
            };
            let r = s.totp(&f.value).await;
            p.session = Some(s);
            advance(&a, &st, p, r).await
        }
        Step::MailboxPassword => {
            let Some(mut s) = p.session.take() else {
                return error_page(&a, "sign-in state lost");
            };
            let r = s.mailbox_password(SecretString::from(f.value)).await;
            p.session = Some(s);
            advance(&a, &st, p, r).await
        }
        Step::HumanVerification(hv) => {
            p.hv_retried = true;
            match LoginSession::start(
                st.engine.clone(),
                &p.username,
                p.password.clone(),
                Some(&hv),
                &p.token_name,
            )
            .await
            {
                Ok((session, step)) => {
                    p.session = Some(session);
                    advance(&a, &st, p, Ok(step)).await
                }
                Err(e) => advance(&a, &st, p, Err(e)).await,
            }
        }
    }
}

/// Shows a freshly created token once, with client set-up snippets.
pub fn credentials_page(a: &Admin, st: &WebState, account_id: &str, token: &str) -> Response {
    let email = st
        .engine
        .store()
        .account(account_id)
        .map(|a| a.email)
        .unwrap_or_default();
    let body = format!(
        r#"<div class="ok" role="status"><p>Client credentials for <strong>{email}</strong>. This token is shown only once: copy it into your mail client now.</p></div>
<label for="tok">Token</label>
<pre id="tok">{token}</pre>
<h3>aerc (accounts.conf)</h3>
<pre>source   = jmap+oauthbearer://:{token}@127.0.0.1:8443/.well-known/jmap
outgoing = jmap://</pre>
<p class="hint">Change the host and port to match your server. aerc needs HTTPS: trust the certificate from
<a href="/admin/cert.pem">Download TLS certificate</a>, for example with <code>SSL_CERT_FILE</code>.</p>
<p><a class="button" href="/admin">Back to accounts</a></p>"#,
        email = esc(&email),
        token = esc(token),
    );
    page("Client credentials", Some(&a.csrf), &body)
}
