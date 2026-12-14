// SPDX-License-Identifier: AGPL-3.0-or-later
//! HTML helpers: escaping and the page layout.

use axum::http::{HeaderValue, header};
use axum::response::{Html, IntoResponse, Response};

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

/// A full page with security headers. `nav` is shown only when signed in.
#[must_use]
pub fn page(title: &str, signed_in: Option<&str>, body: &str) -> Response {
    let nav = match signed_in {
        Some(token) => format!(
            r#"<nav aria-label="Main"><form method="post" action="/admin/logout">{}<button class="secondary" type="submit">Sign out</button></form></nav>"#,
            csrf(token)
        ),
        None => String::new(),
    };
    let html = format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} – {app}</title>
<link rel="stylesheet" href="/admin/style.css">
</head>
<body>
<a class="skip" href="#main">Skip to main content</a>
<header>
  <div><h1>{app}</h1><p>{notice}</p></div>
  {nav}
</header>
<main id="main">
<h2>{title}</h2>
{body}
</main>
<footer><p class="hint">Version {version}. Licensed AGPL-3.0-or-later.</p></footer>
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
