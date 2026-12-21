// SPDX-License-Identifier: AGPL-3.0-or-later
//! Client tokens on the dashboard: list, create, show again and revoke.

use axum::extract::{Form, Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use pmbj_store::accounts::Account;
use pmbj_store::tokens::TokenInfo;
use serde::Deserialize;

use crate::dashboard::{self, day, when};
use crate::html::{back_link, csrf, esc, problem, stale_form};
use crate::icons::Icon;
use crate::session::Admin;
use crate::ui::CsrfForm;
use crate::{WebState, connect};

/// A token the user asked to see: only this one is put in the page.
pub struct Revealed {
    id: String,
    token: String,
}

/// The show/hide control, and the token itself when it is being shown.
fn toggle(a: &Admin, t: &TokenInfo, shown: Option<&Revealed>) -> (String, String) {
    let (id, name) = (esc(&t.id), esc(&t.name));
    if let Some(r) = shown.filter(|r| r.id == t.id) {
        return (
            format!(
                r##"<a class="button secondary" href="/admin#tok-{id}" aria-label="Hide token for {name}">{}Hide token</a>"##,
                Icon::EyeOff.svg()
            ),
            format!(
                r#"<div class="token" role="status"><pre class="copy">{}</pre><p class="hint">Click the token to select all of it, then copy it into your mail app.</p></div>"#,
                esc(&r.token)
            ),
        );
    }
    if t.revealable {
        return (
            format!(
                r#"<form method="post" action="/admin/tokens/{id}/reveal#tok-{id}">{}<button class="secondary" type="submit" aria-label="Show token for {name}">{}Show token</button></form>"#,
                csrf(&a.csrf),
                Icon::Eye.svg()
            ),
            String::new(),
        );
    }
    (
        String::new(),
        r#"<p class="hint token">This token was made before tokens could be shown again, but it still works. If you need one you can see, connect the app again below.</p>"#.to_owned(),
    )
}

/// The account's active tokens, or `None` if there are none.
pub fn list(a: &Admin, st: &WebState, acc: &Account, shown: Option<&Revealed>) -> Option<String> {
    let tokens = st.engine.store().tokens(Some(&acc.id)).unwrap_or_default();
    let mut o = String::new();
    for t in tokens.iter().filter(|t| !t.revoked) {
        let used = t.last_used.map_or_else(
            || "Not used yet".to_owned(),
            |u| format!("Last used {}", when(u)),
        );
        let expires = t
            .expires_at
            .map_or_else(String::new, |e| format!(" · Expires {}", day(e)));
        let (control, below) = toggle(a, t, shown);
        o.push_str(&format!(
            r#"<li id="tok-{id}">{icon}<div class="about"><strong>{name}</strong><span class="hint">{used} · Added {added}{expires}</span></div>
<div class="controls">{control}<form method="post" action="/admin/tokens/{id}/revoke">{csrf}<button class="danger" type="submit" aria-label="Disconnect {name}">Disconnect</button></form></div>{below}</li>"#,
            icon = Icon::Device.svg(),
            name = esc(&t.name),
            added = day(t.created_at),
            id = esc(&t.id),
            csrf = csrf(&a.csrf),
        ));
    }
    (!o.is_empty()).then(|| format!(r#"<ul class="devices">{o}</ul>"#))
}

/// Shows the dashboard with one token visible.
pub async fn reveal(
    a: Admin,
    State(st): State<WebState>,
    Path(id): Path<String>,
    Form(f): Form<CsrfForm>,
) -> Response {
    if !a.check_csrf(&f.csrf) {
        return stale_form();
    }
    let failed = |detail: Option<&str>| {
        problem(
            "That didn’t work this time",
            Some(&a.csrf),
            "We couldn’t show that token. You can disconnect the mail app and connect it again to get a new one.",
            detail,
            &back_link(),
        )
    };
    match st.engine.store().reveal_token(&id) {
        Ok(Some(token)) => dashboard::render(&a, &st, Some(&Revealed { id, token })),
        Ok(None) => failed(None),
        Err(e) => failed(Some(&e.to_string())),
    }
}

#[derive(Deserialize)]
pub struct TokenForm {
    csrf: String,
    name: String,
    #[serde(default)]
    expires: String,
}

pub async fn create(
    a: Admin,
    State(st): State<WebState>,
    Path(id): Path<String>,
    Form(f): Form<TokenForm>,
) -> Response {
    if !a.check_csrf(&f.csrf) {
        return stale_form();
    }
    let expires = f.expires.trim().parse::<u32>().ok();
    match st.engine.store().create_token(&id, &f.name, expires) {
        Ok((_, token)) => connect::page(&a, &st, &id, &token, false),
        Err(e) => problem(
            "That didn’t work this time",
            Some(&a.csrf),
            "We couldn’t create a token for that mail app.",
            Some(&e.to_string()),
            &back_link(),
        ),
    }
}

pub async fn revoke(
    a: Admin,
    State(st): State<WebState>,
    Path(id): Path<String>,
    Form(f): Form<CsrfForm>,
) -> Response {
    if !a.check_csrf(&f.csrf) {
        return stale_form();
    }
    let _ = st.engine.store().revoke_token(&id);
    Redirect::to("/admin").into_response()
}
