// SPDX-License-Identifier: AGPL-3.0-or-later
//! Blob download: whole messages, single MIME parts, and uploads.

use pmbj_engine::Engine;

use crate::error::{MResult, MethodError};

/// Returns the bytes and a detected content type, or `None` if unknown.
pub async fn download(
    engine: &Engine,
    account: &str,
    blob_id: &str,
) -> MResult<Option<(Vec<u8>, String)>> {
    let store = engine.store();
    if blob_id.starts_with('U') {
        return Ok(store
            .upload(account, blob_id)?
            .map(|b| (b.data, b.mime_type)));
    }
    let (email_id, part) = if let Some(rest) = blob_id.strip_prefix('m') {
        (rest, None)
    } else if let Some(rest) = blob_id.strip_prefix('p') {
        let (e, p) = rest
            .rsplit_once('.')
            .ok_or_else(|| MethodError::invalid_arguments("bad blob id"))?;
        (
            e,
            Some(
                p.parse::<u32>()
                    .map_err(|_| MethodError::invalid_arguments("bad blob id"))?,
            ),
        )
    } else {
        return Ok(None);
    };
    let Some(row) = store.email(account, email_id)? else {
        return Ok(None);
    };
    let raw = match store.body(row.rowid)? {
        Some(r) => r,
        None => {
            let acc = engine.account(account).await?;
            pmbj_engine::body::fetch(engine, &acc, &row).await?
        }
    };
    match part {
        None => Ok(Some((raw, "message/rfc822".to_owned()))),
        Some(id) => {
            let Some(msg) = mail_parser::MessageParser::new().parse(&raw[..]) else {
                return Ok(None);
            };
            let Some(p) = msg.part(id) else {
                return Ok(None);
            };
            let ct = p.content_type().map_or_else(
                || "application/octet-stream".to_owned(),
                |c| {
                    c.subtype()
                        .map_or_else(|| c.ctype().to_owned(), |s| format!("{}/{s}", c.ctype()))
                },
            );
            Ok(Some((p.decoded().into_owned(), ct)))
        }
    }
}
