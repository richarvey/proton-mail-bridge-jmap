// SPDX-License-Identifier: AGPL-3.0-or-later
//! Uploaded blobs (attachments and raw messages for Email/import or drafts).
//! Blobs of existing messages are addressed by id and served from the body cache.

use rusqlite::{OptionalExtension, params};

use crate::{Result, Store, new_id, now};

#[derive(Debug, Clone)]
pub struct UploadedBlob {
    pub id: String,
    pub mime_type: String,
    pub data: Vec<u8>,
}

impl Store {
    pub fn put_upload(&self, account: &str, mime_type: &str, data: &[u8]) -> Result<String> {
        let id = new_id('U');
        self.with(|c| {
            c.execute(
                "INSERT INTO blobs(id, account_id, kind, data, mime_type, created_at) VALUES (?1, ?2, 'upload', ?3, ?4, ?5)",
                params![id, account, data, mime_type, now()],
            )?;
            Ok(())
        })?;
        Ok(id)
    }

    pub fn upload(&self, account: &str, id: &str) -> Result<Option<UploadedBlob>> {
        self.with(|c| {
            Ok(c.query_row(
                "SELECT id, mime_type, data FROM blobs WHERE account_id = ?1 AND id = ?2 AND kind = 'upload'",
                params![account, id],
                |r| {
                    Ok(UploadedBlob {
                        id: r.get(0)?,
                        mime_type: r.get(1)?,
                        data: r.get::<_, Option<Vec<u8>>>(2)?.unwrap_or_default(),
                    })
                },
            )
            .optional()?)
        })
    }

    /// Deletes uploads older than `max_age_secs` (RFC 8620 §6.1 allows expiry).
    pub fn prune_uploads(&self, max_age_secs: i64) -> Result<usize> {
        self.with(|c| {
            Ok(c.execute(
                "DELETE FROM blobs WHERE kind = 'upload' AND created_at < ?1",
                [now() - max_age_secs],
            )?)
        })
    }
}

impl Store {
    /// Remembers a sent message (hash of content + recipients) for 30 minutes,
    /// so a client's copy into Sent resolves to Proton's own sent copy.
    pub fn record_sent(&self, account: &str, hash: &str, proton_id: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO sent_recorder(account_id, hash, proton_id, at) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(account_id, hash) DO UPDATE SET proton_id = excluded.proton_id, at = excluded.at",
                params![account, hash, proton_id, now()],
            )?;
            c.execute("DELETE FROM sent_recorder WHERE at < ?1", [now() - 1800])?;
            Ok(())
        })
    }

    pub fn find_sent(&self, account: &str, hash: &str) -> Result<Option<String>> {
        self.with(|c| {
            Ok(c.query_row(
                "SELECT proton_id FROM sent_recorder WHERE account_id = ?1 AND hash = ?2 AND at >= ?3",
                params![account, hash, now() - 1800],
                |r| r.get(0),
            )
            .optional()?)
        })
    }
}
