// SPDX-License-Identifier: AGPL-3.0-or-later
//! HTML helpers: escaping and the page layout.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

use crate::icons::Icon;

/// Escapes text for HTML element content and double-quoted attributes.
#[must_use]
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

/// Hidden CSRF field for forms.
#[must_use]
pub fn csrf(token: &str) -> String {
    format!(
        r#"<input type="hidden" name="csrf" value="{}">"#,
        esc(token)
    )
}

/// Kinds of notice, each with its own icon and colour.
#[derive(Clone, Copy)]
pub enum Tone {
    Info,
    Problem,
    Success,
}

/// A highlighted message. `inner` is HTML and must already be escaped.
#[must_use]
pub fn notice(tone: Tone, inner: &str) -> String {
    let (class, role, icon) = match tone {
        Tone::Info => ("notice", "", Icon::Lock),
        Tone::Problem => ("notice error", r#" role="alert""#, Icon::Alert),
        Tone::Success => ("notice ok", r#" role="status""#, Icon::Check),
    };
    format!(
        r#"<div class="{class}"{role}>{}<div>{inner}</div></div>"#,
        icon.svg()
    )
}

/// A page saying something went wrong, with the exact error tucked away.
/// `next` is trusted HTML: the ways forward.
#[must_use]
pub fn problem(
    title: &str,
    signed_in: Option<&str>,
    message: &str,
    detail: Option<&str>,
    next: &str,
) -> Response {
    let detail = detail.map_or_else(String::new, |d| {
        format!(
            r#"<details><summary class="quiet">Technical details</summary><pre>{}</pre></details>"#,
            esc(d)
        )
    });
    let inner = format!("<p>{}</p>{detail}", esc(message));
    form_page(
        title,
        signed_in,
        &format!(
            r#"{}<div class="actions">{next}</div>"#,
            notice(Tone::Problem, &inner)
        ),
    )
}

/// Shown when a form's CSRF token does not match, usually an old browser tab.
#[must_use]
pub fn stale_form() -> Response {
    let mut r = problem(
        "Let’s try that again",
        None,
        "This page had been open for a while, so we didn’t make any changes. Go back to your accounts and try once more.",
        None,
        &back_link(),
    );
    *r.status_mut() = StatusCode::FORBIDDEN;
    r
}

/// Button back to the dashboard.
#[must_use]
pub fn back_link() -> String {
    format!(
        r#"<a class="button secondary" href="/admin">{}Back to accounts</a>"#,
        Icon::Back.svg()
    )
}

/// A full page with security headers. `signed_in` carries the CSRF token.
#[must_use]
pub fn page(title: &str, signed_in: Option<&str>, body: &str) -> Response {
    layout(title, signed_in, "", body)
}

/// Like [`page`], in a narrower column suited to a single form.
#[must_use]
pub fn form_page(title: &str, signed_in: Option<&str>, body: &str) -> Response {
    layout(title, signed_in, r#" class="narrow""#, body)
}

fn layout(title: &str, signed_in: Option<&str>, main_attrs: &str, body: &str) -> Response {
    let nav = signed_in.map_or_else(String::new, |token| {
        format!(
            r#"<nav aria-label="Main"><form method="post" action="/admin/logout">{}<button class="secondary" type="submit">{}Sign out</button></form></nav>"#,
            csrf(token),
            Icon::SignOut.svg()
        )
    });
    let html = format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} – {app}</title>
<link rel="icon" type="image/svg+xml" href="/admin/icon.svg">
<link rel="stylesheet" href="/admin/style.css">
</head>
<body>
<a class="skip" href="#main">Skip to main content</a>
<header class="top"><div class="bar">
<a class="brand" href="/admin"><img src="/admin/icon.svg" alt="" width="36" height="36">{app}</a>
{nav}
</div></header>
<main id="main"{main_attrs}>
<h1>{title}</h1>
{body}
</main>
<footer><p>{notice}</p><p>Version {version}. Licensed AGPL-3.0-or-later.</p></footer>
</body>
</html>"##,
        title = esc(title),
        app = pmbj_common::APP_NAME,
        notice = esc(pmbj_common::UNOFFICIAL_NOTICE),
        version = pmbj_common::APP_VERSION,
    );
    secure(Html(html).into_response())
}

/// Adds the security headers every admin response carries.
#[must_use]
pub fn secure(mut r: Response) -> Response {
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_everything_dangerous() {
        assert_eq!(
            esc(r#"<a href="x">'&"#),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;"
        );
    }
}
