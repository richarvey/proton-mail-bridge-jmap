// SPDX-License-Identifier: AGPL-3.0-or-later
//! The add-account flow: Proton password, then TOTP / mailbox password /
//! human verification as Proton asks. Ends at [`crate::connect`].

use axum::extract::{Form, Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use pmbj_engine::login::{LoginSession, LoginStep};
use secrecy::SecretString;
use serde::Deserialize;

use crate::html::{Tone, back_link, csrf, esc, form_page, notice, problem, stale_form};
use crate::icons::Icon;
use crate::pending::{Pending, Step};
use crate::session::Admin;
use crate::words::{Friendly, sign_in_error};
use crate::{WebState, connect};

const PENDING_SECS: i64 = 15 * 60;

const TITLE: &str = "Add a Proton account";

fn error_page(a: &Admin, f: &Friendly) -> Response {
    let next = format!(
        r#"<a class="button" href="/admin/accounts/new">Try again</a>{}"#,
        back_link()
    );
    problem(
        "That didn’t work this time",
        Some(&a.csrf),
        f.message,
        f.detail.as_deref(),
        &next,
    )
}

fn expired(a: &Admin) -> Response {
    error_page(
        a,
        &Friendly {
            message: "This sign-in timed out, so we’ve cleared it to keep your account safe. You can start again whenever you’re ready.",
            detail: None,
        },
    )
}

/// The three stages of adding an account; `now` counts from 0.
pub fn progress(now: usize) -> String {
    let stages = [
        (Icon::Person, "Sign in"),
        (Icon::Lock, "Confirm it’s you"),
        (Icon::Device, "Connect your mail app"),
    ];
    let mut o = String::from(r#"<ol class="progress" aria-label="Set-up progress">"#);
    for (i, (icon, name)) in stages.into_iter().enumerate() {
        let icon = if i < now { Icon::Check } else { icon }.svg();
        let current = if i == now {
            r#" aria-current="step""#
        } else {
            ""
        };
        let done = if i < now {
            r#"<span class="skip">, done</span>"#
        } else {
            ""
        };
        o.push_str(&format!(
            "<li{current}>{icon}<span>{name}{done}</span></li>"
        ));
    }
    o.push_str("</ol>");
    o
}

pub async fn new_page(a: Admin) -> Response {
    let body = format!(
        r#"{progress}
<p class="lead">Sign in with your usual Proton details and we’ll get your mail ready.</p>
<form class="card" method="post" action="/admin/accounts/new">{csrf}
<label for="username">Proton username or email</label>
<input id="username" name="username" type="text" autocomplete="username" autocapitalize="none" spellcheck="false" required>
<label for="password">Proton password</label>
<input id="password" name="password" type="password" autocomplete="current-password" required aria-describedby="pw-hint">
<p id="pw-hint" class="hint">We use this to sign in and unlock your mail. The password itself isn’t saved.</p>
<label for="token_name">Which device or mail app is this for?</label>
<input id="token_name" name="token_name" type="text" value="My mail app" required maxlength="100" aria-describedby="tn-hint">
<p id="tn-hint" class="hint">Just a name to help you recognise it later, such as “Laptop”.</p>
<button type="submit">Continue</button>
<p class="hint">Signing in can take a few moments.</p>
</form>
{notice}"#,
        progress = progress(0),
        csrf = csrf(&a.csrf),
        notice = notice(
            Tone::Info,
            &format!(
                "<p>Proton may show this sign-in as “Unknown application”. That’s this bridge: it’s an independent project, and it introduces itself to Proton as <code>{}</code>.</p>",
                esc(&pmbj_common::default_app_version())
            )
        ),
    );
    form_page(TITLE, Some(&a.csrf), &body)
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
            connect::page(a, st, &account.id, &token, true)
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
        // Includes a second verification request: we stop rather than loop.
        Err(e) => error_page(a, &sign_in_error(&e)),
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
        return stale_form();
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
        return expired(&a);
    };
    let form = |inner: &str| {
        format!(
            r#"<form class="card" method="post" action="/admin/accounts/step/{}">{}{inner}</form>"#,
            esc(&pid),
            csrf(&a.csrf)
        )
    };
    let (title, body) = match &p.step {
        Step::Totp => (
            "Enter your two-factor code",
            form(
                r#"<label for="code">Code from your authenticator app</label>
<input id="code" name="value" type="text" inputmode="numeric" autocomplete="one-time-code" required aria-describedby="code-hint">
<p id="code-hint" class="hint">Codes change every 30 seconds. If yours is about to run out, wait for the next one.</p>
<button type="submit">Continue</button>"#,
            ),
        ),
        Step::MailboxPassword => (
            "Unlock your mailbox",
            form(
                r#"<p>Your account has a second password that protects your messages. Enter it here so your mail app can read them.</p>
<label for="mbp">Mailbox password</label>
<input id="mbp" name="value" type="password" autocomplete="current-password" required aria-describedby="mbp-hint">
<p id="mbp-hint" class="hint">Proton also calls this your second password. The password itself isn’t saved.</p>
<button type="submit">Unlock</button>"#,
            ),
        ),
        Step::HumanVerification(hv) => (
            "A quick check from Proton",
            form(&format!(
                r#"<p>Proton would like to make sure there’s a real person signing in. This is a routine check, and it’s one for you to complete on Proton’s own page.</p>
<ol>
<li>Open Proton’s page using the button below.</li>
<li>Follow the steps there.</li>
<li>Come back to this tab and choose “I’ve finished”.</li>
</ol>
<input type="hidden" name="value" value="done">
<div class="actions"><a class="button" href="{url}" target="_blank" rel="noopener noreferrer">{icon}Open Proton’s page<span class="skip"> (opens in a new tab)</span></a>
<button class="secondary" type="submit">I’ve finished</button></div>"#,
                url = esc(&hv.verify_url()),
                icon = Icon::External.svg(),
            )),
        ),
    };
    let body = format!("{}{body}", progress(1));
    // Put it back for the POST.
    if let Ok(mut m) = st.sessions.pending.lock() {
        m.insert(pid, p);
    }
    form_page(title, Some(&a.csrf), &body)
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
        return stale_form();
    }
    let Some(mut p) = take(&a, &st, &pid) else {
        return expired(&a);
    };
    match std::mem::replace(&mut p.step, Step::Totp) {
        Step::Totp => {
            let Some(mut s) = p.session.take() else {
                return expired(&a);
            };
            let r = s.totp(&f.value).await;
            p.session = Some(s);
            advance(&a, &st, p, r).await
        }
        Step::MailboxPassword => {
            let Some(mut s) = p.session.take() else {
                return expired(&a);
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
