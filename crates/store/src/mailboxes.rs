// SPDX-License-Identifier: AGPL-3.0-or-later
//! Mailboxes (Proton labels and folders).

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

use crate::changes::{Op, kind, record};
use crate::{Result, Store, new_id};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MailboxRow {
    pub id: String,
    pub proton_id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub role: Option<String>,
    /// `system`, `folder` or `label`.
    pub kind: String,
    pub sort_order: i64,
    pub color: String,
}

/// Mailbox data from Proton, keyed by Proton label id.
#[derive(Debug, Clone)]
pub struct MailboxUpsert {
    pub proton_id: String,
    pub name: String,
    pub parent_proton_id: Option<String>,
    pub role: Option<String>,
    pub kind: String,
    pub sort_order: i64,
    pub color: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct MailboxCounts {
    pub total_emails: i64,
    pub unread_emails: i64,
    pub total_threads: i64,
    pub unread_threads: i64,
}

const COLS: &str = "id, proton_id, name, parent_id, role, kind, sort_order, color";

fn row(r: &Row<'_>) -> rusqlite::Result<MailboxRow> {
    Ok(MailboxRow {
        id: r.get(0)?,
        proton_id: r.get(1)?,
        name: r.get(2)?,
        parent_id: r.get(3)?,
        role: r.get(4)?,
        kind: r.get(5)?,
        sort_order: r.get(6)?,
        color: r.get(7)?,
    })
}

pub(crate) fn by_proton(
    c: &Connection,
    account: &str,
    proton_id: &str,
) -> Result<Option<MailboxRow>> {
    Ok(c.query_row(
        &format!("SELECT {COLS} FROM mailboxes WHERE account_id = ?1 AND proton_id = ?2"),
        params![account, proton_id],
        row,
    )
    .optional()?)
}

/// Map of Proton label id to JMAP mailbox id for an account.
pub(crate) fn proton_map(c: &Connection, account: &str) -> Result<HashMap<String, String>> {
    let mut st = c.prepare("SELECT proton_id, id FROM mailboxes WHERE account_id = ?1")?;
    let v = st
        .query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<HashMap<String, String>>>()?;
    Ok(v)
}

impl Store {
    /// Inserts or updates a mailbox; records a change only if something differs.
    pub fn upsert_mailbox(&self, account: &str, m: &MailboxUpsert) -> Result<String> {
        self.tx(|t| {
            let parent = match &m.parent_proton_id {
                Some(p) if !p.is_empty() => by_proton(t, account, p)?.map(|r| r.id),
                _ => None,
            };
            if let Some(cur) = by_proton(t, account, &m.proton_id)? {
                let changed = cur.name != m.name
                    || cur.parent_id != parent
                    || cur.role != m.role
                    || cur.kind != m.kind
                    || cur.sort_order != m.sort_order
                    || cur.color != m.color;
                if changed {
                    t.execute(
                        "UPDATE mailboxes SET name = ?3, parent_id = ?4, role = ?5, kind = ?6, sort_order = ?7, color = ?8 \
                         WHERE account_id = ?1 AND id = ?2",
                        params![account, cur.id, m.name, parent, m.role, m.kind, m.sort_order, m.color],
                    )?;
                    record(t, account, kind::MAILBOX, &cur.id, Op::Updated)?;
                }
                return Ok(cur.id);
            }
            let id = new_id('M');
            t.execute(
                "INSERT INTO mailboxes(account_id, id, proton_id, name, parent_id, role, kind, sort_order, color) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![account, id, m.proton_id, m.name, parent, m.role, m.kind, m.sort_order, m.color],
            )?;
            record(t, account, kind::MAILBOX, &id, Op::Created)?;
            Ok(id)
        })
    }

    /// Removes a mailbox. Emails lose the membership (and are recorded as updated).
    pub fn delete_mailbox_by_proton(&self, account: &str, proton_id: &str) -> Result<()> {
        self.tx(|t| {
            let Some(mb) = by_proton(t, account, proton_id)? else { return Ok(()) };
            let emails: Vec<String> = {
                let mut st = t.prepare(
                    "SELECT e.id FROM emails e JOIN email_mailboxes em ON em.email_rowid = e.rowid_ \
                     WHERE e.account_id = ?1 AND em.mailbox_id = ?2",
                )?;
                st.query_map(params![account, mb.id], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            t.execute("DELETE FROM email_mailboxes WHERE mailbox_id = ?1", [&mb.id])?;
            for e in emails {
                record(t, account, kind::EMAIL, &e, Op::Updated)?;
            }
            // Children move up to the root, as Proton does.
            let children: Vec<String> = {
                let mut st = t.prepare("SELECT id FROM mailboxes WHERE account_id = ?1 AND parent_id = ?2")?;
                st.query_map(params![account, mb.id], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            t.execute(
                "UPDATE mailboxes SET parent_id = NULL WHERE account_id = ?1 AND parent_id = ?2",
                params![account, mb.id],
            )?;
            for ch in children {
                record(t, account, kind::MAILBOX, &ch, Op::Updated)?;
            }
            t.execute("DELETE FROM mailboxes WHERE account_id = ?1 AND id = ?2", params![account, mb.id])?;
            record(t, account, kind::MAILBOX, &mb.id, Op::Destroyed)?;
            Ok(())
        })
    }

    pub fn mailboxes(&self, account: &str) -> Result<Vec<MailboxRow>> {
        self.with(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {COLS} FROM mailboxes WHERE account_id = ?1 ORDER BY sort_order, name"
            ))?;
            let v = st
                .query_map([account], row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
        })
    }

    pub fn mailbox(&self, account: &str, id: &str) -> Result<Option<MailboxRow>> {
        self.with(|c| {
            Ok(c.query_row(
                &format!("SELECT {COLS} FROM mailboxes WHERE account_id = ?1 AND id = ?2"),
                params![account, id],
                row,
            )
            .optional()?)
        })
    }

    pub fn mailbox_by_proton(&self, account: &str, proton_id: &str) -> Result<Option<MailboxRow>> {
        self.with(|c| by_proton(c, account, proton_id))
    }

    /// Email and thread counts per mailbox.
    pub fn mailbox_counts(&self, account: &str) -> Result<HashMap<String, MailboxCounts>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT em.mailbox_id, COUNT(*), SUM(e.unread), COUNT(DISTINCT e.thread_id), \
                 COUNT(DISTINCT CASE WHEN e.unread = 1 THEN e.thread_id END) \
                 FROM email_mailboxes em JOIN emails e ON e.rowid_ = em.email_rowid \
                 WHERE e.account_id = ?1 GROUP BY em.mailbox_id",
            )?;
            let v = st
                .query_map([account], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        MailboxCounts {
                            total_emails: r.get(1)?,
                            unread_emails: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                            total_threads: r.get(3)?,
                            unread_threads: r.get(4)?,
                        },
                    ))
                })?
                .collect::<rusqlite::Result<HashMap<_, _>>>()?;
            Ok(v)
        })
    }
}
