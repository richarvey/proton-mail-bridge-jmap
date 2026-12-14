// SPDX-License-Identifier: AGPL-3.0-or-later
//! Creating emails from raw RFC 5322 messages: Proton drafts (Email/import or
//! Email/set create into Drafts) and imports (anywhere else).

use std::collections::BTreeSet;

use mail_parser::{Message, MessageParser, PartKind};
use pmbj_proton::api_send::{self, AttachmentUpload, DraftReq, draft_action};
use pmbj_proton::types::{MailAddress, label_type, system_label};
use pmbj_store::emails::EmailRow;
use sha2::{Digest, Sha256};

use crate::account::Account;
use crate::{Engine, Error, Result};

fn addresses(l: Option<mail_parser::AddressList<'_>>) -> Vec<MailAddress> {
    l.map(|l| {
        l.mailboxes()
            .filter_map(|m| {
                Some(MailAddress {
                    name: m.name().unwrap_or_default().to_owned(),
                    address: m.address()?.to_owned(),
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Strips `+suffix` from the local part, as Bridge's `SanitizeEmail` does.
fn canonical(email: &str) -> String {
    let lower = email.to_ascii_lowercase();
    match lower.split_once('@') {
        Some((local, domain)) => format!("{}@{domain}", local.split('+').next().unwrap_or(local)),
        None => lower,
    }
}

/// Finds the account address a From header belongs to.
pub async fn sender_address(acc: &Account, from: &str) -> Result<pmbj_proton::types::Address> {
    let want = canonical(from);
    acc.addresses()
        .await
        .into_iter()
        .find(|a| canonical(&a.email) == want)
        .ok_or_else(|| Error::Invalid(format!("{from} is not one of this account's addresses")))
}

/// A stable hash of a message's content and recipients (Bridge's send recorder idea).
#[must_use]
pub fn message_hash(msg: &Message<'_>) -> String {
    let mut h = Sha256::new();
    h.update(msg.subject().unwrap_or_default().as_bytes());
    let mut rcpts: Vec<String> = [msg.to(), msg.cc(), msg.bcc()]
        .into_iter()
        .flat_map(|l| {
            addresses(l)
                .into_iter()
                .map(|a| a.address.to_ascii_lowercase())
        })
        .collect();
    rcpts.sort();
    h.update(rcpts.join(",").as_bytes());
    h.update(msg.body_text(0).unwrap_or_default().trim().as_bytes());
    hex::encode(h.finalize())
}

/// Parent message and draft action from In-Reply-To / References (Bridge `smtp.go:293-441`).
fn parent(engine: &Engine, acc: &Account, msg: &Message<'_>) -> Result<(Option<String>, i64)> {
    let in_reply_to: Vec<String> = msg
        .in_reply_to()
        .map(|l| l.iter().map(str::to_owned).collect())
        .unwrap_or_default();
    let mut refs: Vec<String> = msg
        .references()
        .map(|l| l.iter().map(str::to_owned).collect())
        .unwrap_or_default();
    refs.extend(in_reply_to.iter().cloned());
    let action = if in_reply_to.is_empty() {
        draft_action::FORWARD
    } else {
        draft_action::REPLY
    };
    for r in refs.iter().rev() {
        let rows = engine
            .store()
            .emails_by_external_id(&acc.id, r.trim_matches(['<', '>']))?;
        if let Some(row) = rows.iter().find(|e| e.flags & 3 != 0) {
            return Ok((Some(row.proton_id.clone()), action));
        }
    }
    Ok((None, draft_action::REPLY))
}

/// Creates a Proton draft from a raw message, uploads its attachments, caches
/// the raw message as the draft's body, and returns the stored email.
pub async fn create_draft(engine: &Engine, acc: &Account, raw: &[u8]) -> Result<EmailRow> {
    let msg = MessageParser::new()
        .parse(raw)
        .ok_or_else(|| Error::Invalid("not a valid RFC 5322 message".into()))?;
    let from = addresses(msg.from())
        .into_iter()
        .next()
        .ok_or_else(|| Error::Invalid("a draft needs a From address".into()))?;
    let addr = sender_address(acc, &from.address).await?;
    let crypto = acc.crypto().await;

    let html = msg
        .html_body()
        .next()
        .filter(|p| matches!(p.kind(), PartKind::Html));
    let (body, mime) = match html {
        Some(p) => (p.text().unwrap_or_default().into_owned(), "text/html"),
        None => (
            msg.body_text(0).unwrap_or_default().into_owned(),
            "text/plain",
        ),
    };
    let armored = crypto.encrypt_to_address(&addr.id, body.as_bytes())?;
    let (parent_id, action) = parent(engine, acc, &msg)?;
    let draft = api_send::create_draft(
        &acc.http,
        &DraftReq {
            subject: msg.subject().unwrap_or_default().to_owned(),
            sender: MailAddress {
                name: if from.name.is_empty() {
                    addr.display_name.clone()
                } else {
                    from.name
                },
                address: addr.email.clone(),
            },
            to: addresses(msg.to()),
            cc: addresses(msg.cc()),
            bcc: addresses(msg.bcc()),
            armored_body: armored,
            mime_type: mime.to_owned(),
            external_id: msg.message_id().map(str::to_owned),
            parent_id,
            action,
        },
    )
    .await?;

    for part in msg.attachments() {
        let data = part.decoded();
        let enc = crypto.send().encrypt_attachment(&addr.id, &data)?;
        let ct = part
            .content_type()
            .map(|c| {
                c.subtype()
                    .map_or_else(|| c.ctype().to_owned(), |s| format!("{}/{s}", c.ctype()))
            })
            .unwrap_or_else(|| "application/octet-stream".into());
        let inline = part.is_inline() && part.content_id().is_some();
        api_send::upload_attachment(
            &acc.http,
            &AttachmentUpload {
                message_id: &draft.meta.id,
                filename: part.attachment_name().unwrap_or("attachment"),
                mime_type: &ct,
                disposition: if inline { "inline" } else { "attachment" },
                content_id: part.content_id().unwrap_or_default(),
                key_packets: enc.key_packets,
                data_packet: enc.data_packet,
                signature: enc.signature,
            },
        )
        .await?;
    }
    crate::write::refresh(engine, acc, std::slice::from_ref(&draft.meta.id)).await?;
    let row = engine
        .store()
        .email_by_proton(&acc.id, &draft.meta.id)?
        .ok_or(Error::NotFound)?;
    let (preview, text) = crate::body::extract_text(raw);
    engine.store().put_body(row.rowid, raw, &preview)?;
    let addrs = pmbj_store::search::address_text(&[&row.from, &row.to, &row.cc, &row.bcc]);
    engine
        .store()
        .index_email_body(row.rowid, &row.subject, &addrs, &text)?;
    engine
        .store()
        .email(&acc.id, &row.id)?
        .ok_or(Error::NotFound)
}

/// Wraps a message as PGP/MIME encrypted to the address (go-proton-api `encryptFull`).
fn encrypt_full(
    acc_crypto: &dyn pmbj_proton::crypto::MailCrypto,
    address_id: &str,
    msg: &Message<'_>,
    raw: &[u8],
) -> Result<Vec<u8>> {
    let armored = acc_crypto
        .send()
        .encrypt_and_sign_armored(address_id, raw)?;
    let boundary = hex::encode(rand::random::<[u8; 16]>());
    let mut out = String::new();
    for name in [
        "Message-ID",
        "From",
        "To",
        "Subject",
        "Date",
        "Received",
        "Cc",
    ] {
        if let Some(h) = msg
            .headers()
            .iter()
            .find(|h| h.raw_name().eq_ignore_ascii_case(name))
        {
            out.push_str(&format!(
                "{}:{}",
                h.raw_name(),
                String::from_utf8_lossy(h.raw_value())
            ));
            if !out.ends_with('\n') {
                out.push_str("\r\n");
            }
        }
    }
    out.push_str(&format!(
        "MIME-Version: 1.0\r\nContent-Type: multipart/encrypted; boundary=\"{boundary}\"; protocol=\"application/pgp-encrypted\"\r\n\r\n\
         --{boundary}\r\nContent-Description: PGP/MIME version identification\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\
         --{boundary}\r\nContent-Description: OpenPGP encrypted message\r\nContent-Disposition: inline; filename=encrypted.asc\r\n\
         Content-Type: application/octet-stream; name=\"encrypted.asc\"\r\n\r\n{armored}\r\n--{boundary}--\r\n"
    ));
    Ok(out.into_bytes())
}

/// Imports a raw message into the given Proton labels. If it matches a message
/// we sent in the last 30 minutes and targets Sent, returns that message instead.
pub async fn import(
    engine: &Engine,
    acc: &Account,
    raw: &[u8],
    mailbox_ids: &BTreeSet<String>,
    seen: bool,
) -> Result<EmailRow> {
    let msg = MessageParser::new()
        .parse(raw)
        .ok_or_else(|| Error::Invalid("not a valid RFC 5322 message".into()))?;
    let all = engine.store().mailboxes(&acc.id)?;
    let labels: Vec<String> = mailbox_ids
        .iter()
        .filter_map(|id| all.iter().find(|m| &m.id == id))
        .filter(|m| m.proton_id != system_label::ALL_MAIL)
        .map(|m| m.proton_id.clone())
        .collect();
    let into_sent = labels.iter().any(|l| l == system_label::SENT);
    if into_sent && let Some(pid) = engine.store().find_sent(&acc.id, &message_hash(&msg))? {
        crate::write::refresh(engine, acc, std::slice::from_ref(&pid)).await?;
        if let Some(row) = engine.store().email_by_proton(&acc.id, &pid)? {
            return Ok(row);
        }
    }
    let from = addresses(msg.from()).into_iter().next();
    let addresses_ = acc.addresses().await;
    let addr = match from {
        Some(f) => match sender_address(acc, &f.address).await {
            Ok(a) => a,
            Err(_) => addresses_.first().cloned().ok_or(Error::NotFound)?,
        },
        None => addresses_.first().cloned().ok_or(Error::NotFound)?,
    };
    // Flags as Bridge sets them on APPEND (`connector.go:333-360`): Sent if it
    // lands in Sent, otherwise Received.
    let flags = if into_sent { 2 } else { 1 };
    let crypto = acc.crypto().await;
    let enc = encrypt_full(crypto.as_ref(), &addr.id, &msg, raw)?;
    let pid = api_send::import_message(&acc.http, &addr.id, &labels, !seen, flags, &enc).await?;
    crate::write::refresh(engine, acc, std::slice::from_ref(&pid)).await?;
    let row = engine
        .store()
        .email_by_proton(&acc.id, &pid)?
        .ok_or(Error::NotFound)?;
    let (preview, text) = crate::body::extract_text(raw);
    engine.store().put_body(row.rowid, raw, &preview)?;
    let addrs = pmbj_store::search::address_text(&[&row.from, &row.to, &row.cc, &row.bcc]);
    engine
        .store()
        .index_email_body(row.rowid, &row.subject, &addrs, &text)?;
    let _ = label_type::FOLDER;
    engine
        .store()
        .email(&acc.id, &row.id)?
        .ok_or(Error::NotFound)
}
