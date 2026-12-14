// SPDX-License-Identifier: AGPL-3.0-or-later
//! Fetches, decrypts, rebuilds and caches message bodies; feeds the search index.

use std::sync::Arc;
use std::time::Duration;

use pmbj_proton::api;
use pmbj_store::emails::EmailRow;

use crate::account::Account;
use crate::rfc822::{Part, build};
use crate::{Engine, Result};

/// Characters of body text kept as the JMAP `preview` (RFC 8621 allows up to 256).
const PREVIEW_CHARS: usize = 256;

/// Returns the decrypted RFC 5322 message, from cache or from Proton.
pub async fn fetch(engine: &Engine, acc: &Account, email: &EmailRow) -> Result<Vec<u8>> {
    if let Some(raw) = engine.store().body(email.rowid)? {
        return Ok(raw);
    }
    let msg = api::get_message(&acc.http, &email.proton_id).await?;
    let crypto = acc.crypto().await;
    let body = crypto.decrypt_message(&msg.meta.address_id, &msg.body)?;
    let mut parts = Vec::new();
    // For PGP/MIME the attachments are inside the decrypted body already.
    if !msg.mime_type.eq_ignore_ascii_case("multipart/mixed") {
        for a in &msg.attachments {
            let enc = api::get_attachment(&acc.http, &a.id).await?;
            let data = crypto.decrypt_attachment(&msg.meta.address_id, &a.key_packets, &enc)?;
            let content_id = a.headers.as_ref().and_then(|h| {
                h.as_object()?
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-id"))
                    .and_then(|(_, v)| {
                        v.as_str()
                            .map(str::to_owned)
                            .or_else(|| v.get(0)?.as_str().map(str::to_owned))
                    })
            });
            parts.push(Part {
                name: a.name.clone(),
                mime_type: a.mime_type.clone(),
                disposition: a.disposition.clone(),
                content_id,
                data,
            });
        }
    }
    let raw = build(&msg.header, &msg.mime_type, &body, &parts);
    let (preview, text) = extract_text(&raw);
    let store = engine.store();
    store.put_body(email.rowid, &raw, &preview)?;
    let addrs = pmbj_store::search::address_text(&[&email.from, &email.to, &email.cc, &email.bcc]);
    store.index_email_body(email.rowid, &email.subject, &addrs, &text)?;
    Ok(raw)
}

/// Returns (preview, full plain text) of a message.
#[must_use]
pub fn extract_text(raw: &[u8]) -> (String, String) {
    let Some(msg) = mail_parser::MessageParser::new().parse(raw) else {
        return (String::new(), String::new());
    };
    let text = msg.body_text(0).map(|t| t.to_string()).unwrap_or_default();
    let preview: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(PREVIEW_CHARS)
        .collect();
    (preview, text)
}

/// Slowly fetches bodies of not-yet-indexed messages so search covers old mail.
/// Runs at low priority: one message at a time with a pause between each.
pub async fn index_loop(engine: Arc<Engine>, acc: Arc<Account>) {
    tokio::time::sleep(engine.config().index_delay).await;
    loop {
        let synced = engine
            .store()
            .account(&acc.id)
            .map(|a| a.sync_messages)
            .unwrap_or(false);
        let batch = if synced {
            engine
                .store()
                .emails_without_indexed_body(&acc.id, 20)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if batch.is_empty() {
            tokio::time::sleep(engine.config().index_delay * 10).await;
            continue;
        }
        for (_, proton_id) in batch {
            let row = match engine.store().email_by_proton(&acc.id, &proton_id) {
                Ok(Some(r)) => r,
                _ => continue,
            };
            if let Err(e) = fetch(&engine, &acc, &row).await {
                tracing::debug!(error = %e, "background body fetch failed");
                // Mark as indexed without body so one bad message does not block the queue.
                let _ = engine
                    .store()
                    .index_email_body(row.rowid, &row.subject, "", " ");
            }
            tokio::time::sleep(engine.config().index_delay / 20).await;
        }
    }
}
