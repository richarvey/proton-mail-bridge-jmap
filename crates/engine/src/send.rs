// SPDX-License-Identifier: AGPL-3.0-or-later
//! Sending a draft through Proton. Package building follows go-proton-api
//! (`message_send_types.go`, MIT); recipient handling follows Bridge's
//! behaviour (`internal/services/smtp`, GPL-3.0), see docs/research/03.

use std::collections::{BTreeMap, BTreeSet};

use mail_parser::MessageParser;
use pmbj_proton::api;
use pmbj_proton::api_send::{
    self, MessagePackage, MessageRecipient, RECIPIENT_INTERNAL, SessionKeyJson, b64, scheme,
};
use pmbj_proton::crypto_send::RawSessionKey;
use pmbj_store::emails::EmailRow;

use crate::account::Account;
use crate::send_prefs::{ContactSettings, Pref, PrefInput, decide, parse_vcard, pick_key};
use crate::{Engine, Error, Result};

/// Proton's "recipient does not exist" code (Bridge `smtp/errors.go:44`).
const CODE_RECIPIENT_NOT_FOUND: i64 = 33102;

/// Result of a successful send.
#[derive(Debug, Clone)]
pub struct Sent {
    pub proton_id: String,
}

async fn contact_settings(acc: &Account, email: &str) -> Result<ContactSettings> {
    let emails = api_send::contact_emails(&acc.http, email).await?;
    let Some(ce) = emails
        .into_iter()
        .find(|c| c.email.eq_ignore_ascii_case(email))
    else {
        return Ok(ContactSettings::default());
    };
    let crypto = acc.crypto().await;
    for card in api_send::contact_cards(&acc.http, &ce.contact_id).await? {
        // Signed (2) and encrypted+signed (3) cards carry the PGP settings.
        if card.kind == 2 || card.kind == 3 {
            let text = crypto
                .send()
                .verified_contact_card(card.kind, &card.data, card.signature.as_deref())
                .map_err(|e| {
                    Error::Invalid(format!(
                        "the contact card for {email} failed verification ({e}); not sending"
                    ))
                })?;
            return Ok(parse_vcard(&text, email));
        }
    }
    Ok(ContactSettings::default())
}

async fn recipient_pref(
    acc: &Account,
    email: &str,
    settings: &pmbj_proton::types::MailSettings,
    composer: &str,
) -> Result<Pref> {
    let keys = match api_send::get_public_keys(&acc.http, email).await {
        Ok(k) => k,
        Err(pmbj_proton::Error::Api {
            code: CODE_RECIPIENT_NOT_FOUND,
            ..
        }) => {
            return Err(Error::Invalid(format!("{email} does not exist")));
        }
        Err(e) => return Err(e.into()),
    };
    let crypto = acc.crypto().await;
    let usable: Vec<(Vec<u8>, String)> = keys
        .keys
        .iter()
        .filter(|k| k.flags & 2 != 0) // not obsolete: usable for encryption
        .filter_map(|k| {
            let bytes = k.public_key.as_bytes().to_vec();
            let info = crypto.send().key_info(&bytes)?;
            info.can_encrypt.then_some((bytes, info.fingerprint))
        })
        .collect();
    let contact = contact_settings(acc, email).await?;
    let pinned_fps: Vec<String> = contact
        .keys
        .iter()
        .filter_map(|k| crypto.send().key_info(k).map(|i| i.fingerprint))
        .collect();
    let key = if usable.is_empty() {
        contact
            .keys
            .iter()
            .find(|k| crypto.send().key_info(k).is_some_and(|i| i.can_encrypt))
            .cloned()
    } else {
        pick_key(&usable, &pinned_fps)
    };
    let input = PrefInput {
        internal: keys.recipient_type == RECIPIENT_INTERNAL,
        api_keys: usable.into_iter().map(|(k, _)| k).collect(),
        contact,
        sign_default: settings.sign > 0,
        pgp_scheme_default: if settings.pgp_scheme == scheme::PGP_INLINE {
            scheme::PGP_INLINE
        } else {
            scheme::PGP_MIME
        },
        composer_mime: composer.to_owned(),
    };
    decide(&input, key).map_err(|e| Error::Invalid(format!("{email}: {e}")))
}

/// Removes `Bcc:` header lines from a raw message (deliberately unlike Bridge,
/// which leaves them in PGP/MIME and ClearMIME bodies).
#[must_use]
pub fn strip_bcc(raw: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(raw);
    let Some(split) = text
        .find("\r\n\r\n")
        .map(|i| i + 4)
        .or_else(|| text.find("\n\n").map(|i| i + 2))
    else {
        return raw.to_vec();
    };
    let (head, body) = text.split_at(split);
    let mut out = String::new();
    let mut skipping = false;
    for line in head.split_inclusive('\n') {
        let folded = line.starts_with(' ') || line.starts_with('\t');
        if !folded {
            skipping = line.to_ascii_lowercase().starts_with("bcc:");
        }
        if !skipping {
            out.push_str(line);
        }
    }
    out.push_str(body);
    out.into_bytes()
}

/// Sends a draft. `rcpt` are the envelope recipients; they must all appear in
/// the draft's To/Cc/Bcc.
pub async fn send(
    engine: &Engine,
    acc: &Account,
    draft: &EmailRow,
    identity_address_id: &str,
    rcpt: &[String],
) -> Result<Sent> {
    if !draft.is_draft {
        return Err(Error::Invalid("only drafts can be sent".into()));
    }
    let addr = acc
        .addresses()
        .await
        .into_iter()
        .find(|a| a.id == identity_address_id)
        .ok_or_else(|| Error::Invalid("unknown identity".into()))?;
    if !addr.send || !addr.is_enabled() {
        return Err(Error::Invalid(format!("{} cannot send", addr.email)));
    }
    let raw = crate::body::fetch(engine, acc, draft).await?;
    let parsed = MessageParser::new()
        .parse(&raw[..])
        .ok_or_else(|| Error::Invalid("draft cannot be parsed".into()))?;
    let from = parsed
        .from()
        .and_then(|f| f.first())
        .and_then(|m| m.address().map(str::to_owned))
        .unwrap_or_default();
    if crate::compose::sender_address(acc, &from).await?.id != addr.id {
        return Err(Error::Invalid(
            "the From address does not match the identity".into(),
        ));
    }
    let msg = api::get_message(&acc.http, &draft.proton_id).await?;
    let mut header_rcpts: BTreeSet<String> = BTreeSet::new();
    for l in [&msg.meta.to_list, &msg.meta.cc_list, &msg.meta.bcc_list] {
        header_rcpts.extend(l.iter().map(|a| a.address.to_ascii_lowercase()));
    }
    let rcpts: BTreeSet<String> = if rcpt.is_empty() {
        header_rcpts.clone()
    } else {
        rcpt.iter().map(|r| r.to_ascii_lowercase()).collect()
    };
    if let Some(extra) = rcpts.iter().find(|r| !header_rcpts.contains(*r)) {
        return Err(Error::Invalid(format!(
            "{extra} is not in the message's To, Cc or Bcc"
        )));
    }
    if rcpts.is_empty() {
        return Err(Error::Invalid("no recipients".into()));
    }

    let settings = api::get_mail_settings(&acc.http).await?;
    let composer = if msg.mime_type.eq_ignore_ascii_case("text/plain") {
        "text/plain"
    } else {
        "text/html"
    };
    let mut prefs: BTreeMap<String, Pref> = BTreeMap::new();
    for r in &rcpts {
        prefs.insert(
            r.clone(),
            recipient_pref(acc, r, &settings, composer).await?,
        );
    }

    let crypto = acc.crypto().await;
    let att_keys: BTreeMap<String, RawSessionKey> = msg
        .attachments
        .iter()
        .map(|a| {
            Ok((
                a.id.clone(),
                crypto
                    .send()
                    .attachment_session_key(&addr.id, &a.key_packets)?,
            ))
        })
        .collect::<Result<_>>()?;

    // Bodies per package type (Bridge `smtp_packages.go:33-70`).
    let html = parsed
        .body_html(0)
        .map(|s| s.into_owned())
        .unwrap_or_default();
    let plain = parsed
        .body_text(0)
        .map(|s| s.into_owned())
        .unwrap_or_default();
    let mime_body = strip_bcc(&raw);
    let mut packages = Vec::new();
    for (mime, body) in [
        ("text/html", html.as_bytes()),
        ("text/plain", plain.as_bytes()),
        ("multipart/mixed", &mime_body[..]),
    ] {
        let group: Vec<(&String, &Pref)> =
            prefs.iter().filter(|(_, p)| p.mime_type == mime).collect();
        if group.is_empty() {
            continue;
        }
        let split = crypto.send().encrypt_body(&addr.id, body)?;
        let mut pkg = MessagePackage {
            addresses: BTreeMap::new(),
            mime_type: mime.to_owned(),
            kind: 0,
            body: b64(&split.data_packet),
            body_key: None,
            attachment_keys: BTreeMap::new(),
        };
        for (email, p) in group {
            pkg.kind |= p.scheme;
            let mut r = MessageRecipient {
                kind: p.scheme,
                signature: i64::from(p.sign),
                body_key_packet: None,
                attachment_key_packets: BTreeMap::new(),
            };
            match p.scheme {
                scheme::INTERNAL | scheme::PGP_INLINE | scheme::PGP_MIME => {
                    let key = p
                        .key
                        .as_ref()
                        .ok_or_else(|| Error::Invalid(format!("no key for {email}")))?;
                    r.body_key_packet = Some(b64(&crypto
                        .send()
                        .encrypt_session_key_to(key, &split.session_key)?));
                    if p.scheme != scheme::PGP_MIME {
                        for (id, sk) in &att_keys {
                            r.attachment_key_packets.insert(
                                id.clone(),
                                b64(&crypto.send().encrypt_session_key_to(key, sk)?),
                            );
                        }
                    }
                }
                _ => {
                    pkg.body_key = Some(SessionKeyJson {
                        key: b64(&split.session_key.key),
                        algorithm: split.session_key.algorithm.clone(),
                    });
                    if p.scheme == scheme::CLEAR {
                        for (id, sk) in &att_keys {
                            pkg.attachment_keys.insert(
                                id.clone(),
                                SessionKeyJson {
                                    key: b64(&sk.key),
                                    algorithm: sk.algorithm.clone(),
                                },
                            );
                        }
                    }
                }
            }
            pkg.addresses.insert(email.clone(), r);
        }
        packages.push(pkg);
    }

    let sent = api_send::send_draft(&acc.http, &draft.proton_id, &packages).await?;
    engine.store().record_sent(
        &acc.id,
        &crate::compose::message_hash(&parsed),
        &sent.meta.id,
    )?;
    let mut ids = vec![sent.meta.id.clone()];
    if sent.meta.id != draft.proton_id {
        ids.push(draft.proton_id.clone());
    }
    crate::write::refresh(engine, acc, &ids).await?;
    tracing::info!(account = %acc.id, recipients = rcpts.len(), "message sent");
    Ok(Sent {
        proton_id: sent.meta.id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_bcc_including_folded_lines() {
        let raw =
            b"From: a@x\r\nBcc: secret@x,\r\n  other@x\r\nTo: b@x\r\n\r\nBcc: in body stays\r\n";
        let out = String::from_utf8(strip_bcc(raw)).unwrap();
        assert!(!out.contains("secret@x") && !out.contains("other@x"));
        assert!(out.contains("To: b@x") && out.contains("Bcc: in body stays"));
    }
}
