// SPDX-License-Identifier: AGPL-3.0-or-later
//! The dashboard: accounts and account removal.

use axum::extract::{Form, Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::{DateTime, Utc};
use pmbj_store::accounts::Account;
use serde::Deserialize;

use crate::WebState;
use crate::html::{Tone, back_link, csrf, esc, notice, page, problem, stale_form};
use crate::icons::Icon;
use crate::session::Admin;
use crate::tokens::{self, Revealed};
use crate::ui::has_certificate;

pub fn when(t: i64) -> String {
    DateTime::<Utc>::from_timestamp(t, 0).map_or_else(
        || "unknown".to_owned(),
        |d| d.format("%-d %b %Y, %H:%M UTC").to_string(),
    )
}

pub fn day(t: i64) -> String {
    DateTime::<Utc>::from_timestamp(t, 0).map_or_else(
        || "unknown".to_owned(),
        |d| d.format("%-d %b %Y").to_string(),
    )
}

fn certificate_button(st: &WebState) -> String {
    if !has_certificate(st) {
        return String::new();
    }
    format!(
        r#"<a class="button secondary" href="/admin/cert.pem">{}Download certificate</a>"#,
        Icon::Download.svg()
    )
}

/// First visit: what the set-up involves.
fn welcome(st: &WebState) -> String {
    let certificate = if has_certificate(st) {
        format!(
            "<li>{}<div><h3>Trust the certificate</h3><p>A small file that lets your mail app connect to the bridge securely.</p></div></li>",
            Icon::Certificate.svg()
        )
    } else {
        String::new()
    };
    format!(
        r#"<p class="lead">No accounts yet. Let’s get your Proton mail into your favourite mail app.</p>
<section class="card"><h2>How it works</h2>
<ol class="steps">
<li>{person}<div><h3>Sign in to Proton</h3><p>Use your usual username and password.</p></div></li>
{certificate}
<li>{device}<div><h3>Connect your mail app</h3><p>We’ll give you a token to use in place of your password.</p></div></li>
</ol>
<div class="actions"><a class="button" href="/admin/accounts/new">{plus}Add a Proton account</a></div>
</section>"#,
        person = Icon::Person.svg(),
        device = Icon::Device.svg(),
        plus = Icon::Plus.svg(),
    )
}

/// Status pill and, when something is wrong, what to do about it.
fn status(acc: &Account) -> (String, String) {
    let pill = |class: &str, icon: Icon, text: &str| {
        format!(r#"<span class="pill {class}">{}{text}</span>"#, icon.svg())
    };
    let detail = if acc.status_detail.is_empty() {
        String::new()
    } else {
        format!(
            r#"<details><summary class="quiet">Technical details</summary><pre>{}</pre></details>"#,
            esc(&acc.status_detail)
        )
    };
    match acc.status.as_str() {
        "active" if acc.sync_messages => (pill("ok", Icon::Check, "Up to date"), String::new()),
        "active" => (
            pill("busy", Icon::Sync, "Fetching your mail"),
            String::new(),
        ),
        "needs_login" => (
            pill("warn", Icon::Alert, "Please sign in again"),
            notice(
                Tone::Problem,
                &format!(
                    r#"<p>Proton has signed this account out. Sign in again and your mail will pick up where it left off.</p><p><a href="/admin/accounts/new">Sign in again</a></p>{detail}"#
                ),
            ),
        ),
        _ => (
            pill("warn", Icon::Alert, "Needs attention"),
            notice(
                Tone::Problem,
                &format!(
                    "<p>The bridge couldn’t connect this account to Proton. This often clears by itself within a minute. If it doesn’t, check your internet connection and restart the bridge.</p>{detail}"
                ),
            ),
        ),
    }
}

fn account_card(a: &Admin, st: &WebState, acc: &Account, shown: Option<&Revealed>) -> String {
    let store = st.engine.store();
    let counts = store.mailbox_counts(&acc.id).unwrap_or_default();
    let total = store
        .mailboxes(&acc.id)
        .unwrap_or_default()
        .iter()
        .find(|m| m.role.as_deref() == Some("all"))
        .and_then(|m| counts.get(&m.id))
        .map_or(0, |c| c.total_emails);
    let (pill, advice) = status(acc);
    let devices = tokens::list(a, st, acc, shown);
    let connect = if devices.is_some() {
        "Connect another mail app"
    } else {
        "Connect a mail app"
    };
    let last = acc.last_event_at.map_or_else(
        || "No updates yet".to_owned(),
        |t| format!("Last update {}", when(t)),
    );
    format!(
        r#"<section class="card" aria-labelledby="acc-{id}">
<div class="card-head"><h2 id="acc-{id}">{email}</h2>{pill}</div>
<ul class="facts"><li>{mail}{total} {messages}</li><li>{clock}{last}</li></ul>
{advice}
<h3>Connected mail apps</h3>
{devices}
<details><summary>{plus}{connect}</summary>
<form method="post" action="/admin/accounts/{id}/tokens">{csrf}
<label for="tn-{id}">Name</label>
<input id="tn-{id}" name="name" type="text" required maxlength="100" aria-describedby="tnh-{id}">
<p id="tnh-{id}" class="hint">Something you’ll recognise, such as “Phone”.</p>
<label for="te-{id}">Disconnect automatically after (days, optional)</label>
<input id="te-{id}" name="expires" type="number" min="1" max="3650" aria-describedby="teh-{id}">
<p id="teh-{id}" class="hint">Leave this empty to stay connected until you disconnect it.</p>
<button type="submit">{key}Create token</button>
</form></details>
<details><summary class="quiet">{trash}Remove this account</summary>
<form method="post" action="/admin/accounts/{id}/remove">{csrf}
<p>This signs the bridge out of Proton, disconnects your mail apps and deletes the copy of your mail kept here. Your mail stays safe in Proton, and you can add the account again at any time.</p>
<label class="tick"><input type="checkbox" name="confirm" value="yes" required> Yes, remove {email} from this bridge</label>
<button class="danger" type="submit">Remove account</button>
</form></details>
</section>"#,
        id = esc(&acc.id),
        email = esc(&acc.email),
        messages = if total == 1 { "message" } else { "messages" },
        mail = Icon::Mail.svg(),
        clock = Icon::Clock.svg(),
        plus = Icon::Plus.svg(),
        key = Icon::Key.svg(),
        trash = Icon::Trash.svg(),
        devices = devices.unwrap_or_else(|| {
            "<p>Nothing is connected yet. Connect a mail app to start reading your mail.</p>"
                .to_owned()
        }),
        csrf = csrf(&a.csrf),
    )
}

pub async fn show(a: Admin, State(st): State<WebState>) -> Response {
    render(&a, &st, None)
}

/// The dashboard page, with at most one token visible.
pub fn render(a: &Admin, st: &WebState, shown: Option<&Revealed>) -> Response {
    let accounts = st.engine.store().accounts().unwrap_or_default();
    if accounts.is_empty() {
        return page("Welcome to your bridge", Some(&a.csrf), &welcome(st));
    }
    let mut body = format!(
        r#"<div class="actions"><a class="button" href="/admin/accounts/new">{}Add a Proton account</a>{}</div>"#,
        Icon::Plus.svg(),
        certificate_button(st)
    );
    for acc in &accounts {
        body.push_str(&account_card(a, st, acc, shown));
    }
    body.push_str(&notice(
        Tone::Info,
        "<p>The bridge decrypts your mail so that your mail apps can read it. Each token opens one account’s mail, so look after them as you would a password.</p>",
    ));
    page("Your accounts", Some(&a.csrf), &body)
}

#[derive(Deserialize)]
pub struct RemoveForm {
    csrf: String,
    #[serde(default)]
    confirm: String,
}

pub async fn remove_account(
    a: Admin,
    State(st): State<WebState>,
    Path(id): Path<String>,
    Form(f): Form<RemoveForm>,
) -> Response {
    if !a.check_csrf(&f.csrf) || f.confirm != "yes" {
        return stale_form();
    }
    match st.engine.remove_account(&id).await {
        Ok(()) => Redirect::to("/admin").into_response(),
        Err(e) => problem(
            "That didn’t work this time",
            Some(&a.csrf),
            "We couldn’t finish removing this account.",
            Some(&e.to_string()),
            &back_link(),
        ),
    }
}
