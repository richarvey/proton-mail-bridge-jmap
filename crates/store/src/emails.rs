// SPDX-License-Identifier: AGPL-3.0-or-later
//! Email metadata, thread membership, local keywords and the body cache.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::Serialize;

use crate::changes::{Op, kind, record};
use crate::mailboxes::proton_map;
use crate::{Result, Store, new_id, now};

/// Email data from Proton. Address lists are JSON arrays of `{name, email}`.
#[derive(Debug, Clone, Default)]
pub struct EmailUpsert {
    pub proton_id: String,
    pub thread_key: String,
    pub address_id: String,
    pub external_id: String,
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub reply_to: String,
    pub received_at: i64,
    pub size: i64,
    pub unread: bool,
    pub starred: bool,
    pub flags: i64,
    pub replied: bool,
    pub forwarded: bool,
    pub is_draft: bool,
    pub num_attachments: i64,
    /// Proton label ids; ones without a mailbox (hidden labels) are ignored.
    pub label_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EmailRow {
    pub rowid: i64,
    pub id: String,
    pub proton_id: String,
    pub thread_id: String,
    pub address_id: String,
    pub external_id: String,
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub reply_to: String,
    pub received_at: i64,
    pub size: i64,
    pub unread: bool,
    pub starred: bool,
    pub flags: i64,
    pub replied: bool,
    pub forwarded: bool,
    pub is_draft: bool,
    pub num_attachments: i64,
    pub preview: Option<String>,
    pub mailbox_ids: BTreeSet<String>,
    pub local_keywords: BTreeSet<String>,
}

const COLS: &str = "rowid_, id, proton_id, thread_id, address_id, external_id, subject, sender, to_, cc, bcc, \
    reply_to, received_at, size, unread, starred, flags, replied, forwarded, is_draft, num_attachments, preview";

fn row(r: &Row<'_>) -> rusqlite::Result<EmailRow> {
    Ok(EmailRow {
        rowid: r.get(0)?,
        id: r.get(1)?,
        proton_id: r.get(2)?,
        thread_id: r.get(3)?,
        address_id: r.get(4)?,
        external_id: r.get(5)?,
        subject: r.get(6)?,
        from: r.get(7)?,
        to: r.get(8)?,
        cc: r.get(9)?,
        bcc: r.get(10)?,
        reply_to: r.get(11)?,
        received_at: r.get(12)?,
        size: r.get(13)?,
        unread: r.get(14)?,
        starred: r.get(15)?,
        flags: r.get(16)?,
        replied: r.get(17)?,
        forwarded: r.get(18)?,
        is_draft: r.get(19)?,
        num_attachments: r.get(20)?,
        preview: r.get(21)?,
        mailbox_ids: BTreeSet::new(),
        local_keywords: BTreeSet::new(),
    })
}

fn fill(c: &Connection, mut e: EmailRow) -> Result<EmailRow> {
    let mut st =
        c.prepare_cached("SELECT mailbox_id FROM email_mailboxes WHERE email_rowid = ?1")?;
    e.mailbox_ids = st
        .query_map([e.rowid], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = c.prepare_cached("SELECT keyword FROM email_keywords WHERE email_rowid = ?1")?;
    e.local_keywords = st
        .query_map([e.rowid], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(e)
}

pub(crate) fn get_where(
    c: &Connection,
    account: &str,
    col: &str,
    val: &str,
) -> Result<Option<EmailRow>> {
    let e = c
        .query_row(
            &format!("SELECT {COLS} FROM emails WHERE account_id = ?1 AND {col} = ?2"),
            params![account, val],
            row,
        )
        .optional()?;
    e.map(|e| fill(c, e)).transpose()
}

fn thread_for(t: &Transaction<'_>, account: &str, key: &str) -> Result<(String, bool)> {
    let found: Option<String> = t
        .query_row(
            "SELECT id FROM threads WHERE account_id = ?1 AND thread_key = ?2",
            params![account, key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = found {
        return Ok((id, false));
    }
    let id = new_id('T');
    t.execute(
        "INSERT INTO threads(account_id, id, thread_key) VALUES (?1, ?2, ?3)",
        params![account, id, key],
    )?;
    record(t, account, kind::THREAD, &id, Op::Created)?;
    Ok((id, true))
}

/// Destroys the thread if it has no emails left, otherwise records an update.
fn touch_thread(t: &Transaction<'_>, account: &str, thread_id: &str) -> Result<()> {
    let n: i64 = t.query_row(
        "SELECT COUNT(*) FROM emails WHERE account_id = ?1 AND thread_id = ?2",
        params![account, thread_id],
        |r| r.get(0),
    )?;
    if n == 0 {
        t.execute(
            "DELETE FROM threads WHERE account_id = ?1 AND id = ?2",
            params![account, thread_id],
        )?;
        record(t, account, kind::THREAD, thread_id, Op::Destroyed)?;
    } else {
        record(t, account, kind::THREAD, thread_id, Op::Updated)?;
    }
    Ok(())
}

fn touch_mailboxes<'a>(
    t: &Transaction<'_>,
    account: &str,
    ids: impl IntoIterator<Item = &'a String>,
) -> Result<()> {
    for m in ids {
        record(t, account, kind::MAILBOX, m, Op::Updated)?;
    }
    Ok(())
}

/// What an upsert did, for callers that care (sync statistics, search indexing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upserted {
    Created(String),
    Updated(String),
    Unchanged(String),
}

impl Store {
    /// Inserts or updates an email from Proton metadata, recording Email,
    /// Thread and Mailbox changes only for what actually changed.
    pub fn upsert_email(&self, account: &str, e: &EmailUpsert) -> Result<Upserted> {
        self.tx(|t| {
            let map = proton_map(t, account)?;
            let mailboxes: BTreeSet<String> = e.label_ids.iter().filter_map(|l| map.get(l).cloned()).collect();
            let existing = get_where(t, account, "proton_id", &e.proton_id)?;
            let (rowid, id, old_mailboxes, old_unread, created) = match existing {
                Some(cur) => {
                    let same = cur.subject == e.subject
                        && cur.from == e.from
                        && cur.to == e.to
                        && cur.cc == e.cc
                        && cur.bcc == e.bcc
                        && cur.reply_to == e.reply_to
                        && cur.received_at == e.received_at
                        && cur.size == e.size
                        && cur.unread == e.unread
                        && cur.starred == e.starred
                        && cur.flags == e.flags
                        && cur.replied == e.replied
                        && cur.forwarded == e.forwarded
                        && cur.is_draft == e.is_draft
                        && cur.num_attachments == e.num_attachments
                        && cur.external_id == e.external_id
                        && cur.address_id == e.address_id
                        && cur.mailbox_ids == mailboxes;
                    if same {
                        return Ok(Upserted::Unchanged(cur.id));
                    }
                    t.execute(
                        "UPDATE emails SET address_id=?2, external_id=?3, subject=?4, sender=?5, to_=?6, cc=?7, bcc=?8, \
                         reply_to=?9, received_at=?10, size=?11, unread=?12, starred=?13, flags=?14, replied=?15, \
                         forwarded=?16, is_draft=?17, num_attachments=?18 WHERE rowid_ = ?1",
                        params![
                            cur.rowid, e.address_id, e.external_id, e.subject, e.from, e.to, e.cc, e.bcc, e.reply_to,
                            e.received_at, e.size, e.unread, e.starred, e.flags, e.replied, e.forwarded, e.is_draft,
                            e.num_attachments
                        ],
                    )?;
                    // The server's value has caught up with a local `$answered` overlay.
                    if e.replied {
                        t.execute(
                            "DELETE FROM email_keywords WHERE email_rowid = ?1 AND keyword = '$answered'",
                            [cur.rowid],
                        )?;
                    }
                    record(t, account, kind::EMAIL, &cur.id, Op::Updated)?;
                    if cur.unread != e.unread {
                        record(t, account, kind::THREAD, &cur.thread_id, Op::Updated)?;
                    }
                    (cur.rowid, cur.id, cur.mailbox_ids, cur.unread, false)
                }
                None => {
                    let (thread_id, new_thread) = thread_for(t, account, &e.thread_key)?;
                    let id = new_id('E');
                    t.execute(
                        "INSERT INTO emails(account_id, id, proton_id, thread_id, address_id, external_id, subject, sender, \
                         to_, cc, bcc, reply_to, received_at, size, unread, starred, flags, replied, forwarded, is_draft, \
                         num_attachments) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
                        params![
                            account, id, e.proton_id, thread_id, e.address_id, e.external_id, e.subject, e.from, e.to,
                            e.cc, e.bcc, e.reply_to, e.received_at, e.size, e.unread, e.starred, e.flags, e.replied,
                            e.forwarded, e.is_draft, e.num_attachments
                        ],
                    )?;
                    let rowid = t.last_insert_rowid();
                    let addrs = crate::search::address_text(&[&e.from, &e.to, &e.cc, &e.bcc]);
                    crate::search::index(t, rowid, &e.subject, &addrs, "")?;
                    record(t, account, kind::EMAIL, &id, Op::Created)?;
                    if !new_thread {
                        record(t, account, kind::THREAD, &thread_id, Op::Updated)?;
                    }
                    (rowid, id, BTreeSet::new(), e.unread, true)
                }
            };
            // Mailbox counts change when membership or the unread flag changes.
            let mut touched: BTreeSet<&String> = old_mailboxes.symmetric_difference(&mailboxes).collect();
            if old_unread != e.unread {
                touched.extend(mailboxes.iter());
            }
            if old_mailboxes != mailboxes {
                t.execute("DELETE FROM email_mailboxes WHERE email_rowid = ?1", [rowid])?;
                for m in &mailboxes {
                    t.execute(
                        "INSERT INTO email_mailboxes(email_rowid, mailbox_id) VALUES (?1, ?2)",
                        params![rowid, m],
                    )?;
                }
            }
            touch_mailboxes(t, account, touched)?;
            Ok(if created { Upserted::Created(id) } else { Upserted::Updated(id) })
        })
    }

    /// Removes an email by Proton id. Returns its JMAP id if it existed.
    pub fn delete_email_by_proton(&self, account: &str, proton_id: &str) -> Result<Option<String>> {
        self.tx(|t| {
            let Some(e) = get_where(t, account, "proton_id", proton_id)? else {
                return Ok(None);
            };
            t.execute("DELETE FROM email_fts WHERE rowid = ?1", [e.rowid])?;
            t.execute("DELETE FROM fts_indexed WHERE email_rowid = ?1", [e.rowid])?;
            t.execute("DELETE FROM emails WHERE rowid_ = ?1", [e.rowid])?;
            record(t, account, kind::EMAIL, &e.id, Op::Destroyed)?;
            touch_thread(t, account, &e.thread_id)?;
            touch_mailboxes(t, account, e.mailbox_ids.iter())?;
            Ok(Some(e.id))
        })
    }

    pub fn email(&self, account: &str, id: &str) -> Result<Option<EmailRow>> {
        self.with(|c| get_where(c, account, "id", id))
    }

    pub fn email_by_proton(&self, account: &str, proton_id: &str) -> Result<Option<EmailRow>> {
        self.with(|c| get_where(c, account, "proton_id", proton_id))
    }

    /// Emails whose Message-ID matches (for threading and parent lookup).
    pub fn emails_by_external_id(&self, account: &str, external_id: &str) -> Result<Vec<EmailRow>> {
        self.with(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {COLS} FROM emails WHERE account_id = ?1 AND external_id = ?2 ORDER BY received_at"
            ))?;
            let v = st.query_map(params![account, external_id], row)?.collect::<rusqlite::Result<Vec<_>>>()?;
            v.into_iter().map(|e| fill(c, e)).collect()
        })
    }

    /// Email ids of a thread, oldest first (RFC 8621 §3: sorted by receivedAt).
    pub fn thread_email_ids(&self, account: &str, thread_id: &str) -> Result<Option<Vec<String>>> {
        self.with(|c| {
            let exists: Option<i64> = c
                .query_row(
                    "SELECT 1 FROM threads WHERE account_id = ?1 AND id = ?2",
                    params![account, thread_id],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Ok(None);
            }
            let mut st = c.prepare(
                "SELECT id FROM emails WHERE account_id = ?1 AND thread_id = ?2 ORDER BY received_at, rowid_",
            )?;
            let v = st.query_map(params![account, thread_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(Some(v))
        })
    }

    /// Replaces the locally kept keywords of an email.
    pub fn set_local_keywords(
        &self,
        account: &str,
        id: &str,
        keywords: &BTreeSet<String>,
    ) -> Result<()> {
        self.tx(|t| {
            let Some(e) = get_where(t, account, "id", id)? else {
                return Ok(());
            };
            if &e.local_keywords == keywords {
                return Ok(());
            }
            t.execute(
                "DELETE FROM email_keywords WHERE email_rowid = ?1",
                [e.rowid],
            )?;
            for k in keywords {
                t.execute(
                    "INSERT INTO email_keywords(email_rowid, keyword) VALUES (?1, ?2)",
                    params![e.rowid, k],
                )?;
            }
            record(t, account, kind::EMAIL, &e.id, Op::Updated)?;
            Ok(())
        })
    }

    pub fn put_body(&self, email_rowid: i64, raw: &[u8], preview: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO bodies(email_rowid, raw, fetched_at) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(email_rowid) DO UPDATE SET raw = excluded.raw, fetched_at = excluded.fetched_at",
                params![email_rowid, raw, now()],
            )?;
            c.execute("UPDATE emails SET preview = ?2 WHERE rowid_ = ?1", params![email_rowid, preview])?;
            Ok(())
        })
    }

    pub fn body(&self, email_rowid: i64) -> Result<Option<Vec<u8>>> {
        self.with(|c| {
            Ok(c.query_row(
                "SELECT raw FROM bodies WHERE email_rowid = ?1",
                [email_rowid],
                |r| r.get(0),
            )
            .optional()?)
        })
    }

    /// Proton ids of every email in the account (for resync reconciliation).
    pub fn email_proton_ids(&self, account: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT proton_id FROM emails WHERE account_id = ?1")?;
            let v = st
                .query_map([account], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(v)
        })
    }
}
