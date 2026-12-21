// SPDX-License-Identifier: AGPL-3.0-or-later
//! Shows a freshly created token once, with what a mail app needs to use it.

use axum::response::Response;

use crate::WebState;
use crate::accounts::progress;
use crate::html::{Tone, back_link, esc, notice};
use crate::icons::Icon;
use crate::session::Admin;
use crate::ui::has_certificate;

/// `new_account` is true at the end of the add-account flow.
pub fn page(
    a: &Admin,
    st: &WebState,
    account_id: &str,
    token: &str,
    new_account: bool,
) -> Response {
    let email = st
        .engine
        .store()
        .account(account_id)
        .map(|a| a.email)
        .unwrap_or_default();
    let intro = if new_account {
        "is signed in, and your mail is on its way. One last thing: connect your mail app."
    } else {
        "has a new token, ready for your mail app."
    };
    let certificate = if has_certificate(st) {
        format!(
            r#"<section class="card"><h2>Trust the bridge’s certificate</h2>
<p>This lets your mail app connect securely. Download it and add it to your computer’s trusted certificates. If you’ve done this already, you can skip it.</p>
<p><a class="button secondary" href="/admin/cert.pem">{}Download certificate</a></p></section>"#,
            Icon::Download.svg()
        )
    } else {
        String::new()
    };
    let body = format!(
        r#"{progress}{done}
<section class="card"><h2>Copy your token</h2>
<p>Your mail app uses this instead of your Proton password. We can only show it once, so copy it now. If you lose it, you can always create another.</p>
<pre class="copy">{token}</pre>
<p class="hint">Clicking the token selects all of it. Keep it private: anyone who has it can read this account’s mail.</p></section>
{certificate}
<section class="card"><h2>Set up your mail app</h2>
<p>Choose JMAP as the account type, then enter this server address and use the token to sign in.</p>
<pre class="copy">https://127.0.0.1:8443/.well-known/jmap</pre>
<p class="hint">If the bridge runs on another computer or port, change the address to match.</p>
<details><summary>Using aerc?</summary>
<p>Add this to your account in <code>accounts.conf</code>:</p>
<pre class="copy">source   = jmap+oauthbearer://:{token}@127.0.0.1:8443/.well-known/jmap
outgoing = jmap://</pre>
<p class="hint">To trust the certificate for aerc only, start it with <code>SSL_CERT_FILE</code> set to the downloaded file.</p></details></section>
<div class="actions">{back}</div>"#,
        progress = if new_account {
            progress(2)
        } else {
            String::new()
        },
        done = notice(
            Tone::Success,
            &format!("<p><strong>{}</strong> {intro}</p>", esc(&email))
        ),
        token = esc(token),
        back = back_link(),
    );
    crate::html::page("Connect your mail app", Some(&a.csrf), &body)
}
