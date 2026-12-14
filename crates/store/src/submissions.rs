// SPDX-License-Identifier: AGPL-3.0-or-later
//! EmailSubmission records (sends are final once Proton accepts them).

use rusqlite::{Row, params};
use serde::Serialize;

use crate::changes::{Op, kind, record};
use crate::{Result, Store, new_id, now};

#[derive(Debug, Clone, Serialize)]
pub struct SubmissionRow {
    pub id: String,
    pub identity_id: String,
    pub email_id: String,
    pub thread_id: String,
    pub envelope: String,
    pub send_at: i64,
    pub undo_status: String,
}

fn row(r: &Row<'_>) -> rusqlite::Result<SubmissionRow> {
    Ok(SubmissionRow {
        id: r.get(0)?,
        identity_id: r.get(1)?,
        email_id: r.get(2)?,
        thread_id: r.get(3)?,
        envelope: r.get(4)?,
        send_at: r.get(5)?,
        undo_status: r.get(6)?,
    })
}

impl Store {
    pub fn add_submission(
        &self,
        account: &str,
        identity_id: &str,
        email_id: &str,
        thread_id: &str,
        envelope: &str,
        sent_proton_id: &str,
    ) -> Result<SubmissionRow> {
        let id = new_id('S');
        let t = now();
        self.tx(|tx| {
            tx.execute(
                "INSERT INTO submissions(account_id, id, identity_id, email_id, thread_id, envelope, send_at, undo_status, sent_proton_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'final', ?8)",
                params![account, id, identity_id, email_id, thread_id, envelope, t, sent_proton_id],
            )?;
            record(tx, account, kind::SUBMISSION, &id, Op::Created)?;
            Ok(())
        })?;
        Ok(SubmissionRow {
            id,
            identity_id: identity_id.into(),
            email_id: email_id.into(),
            thread_id: thread_id.into(),
            envelope: envelope.into(),
            send_at: t,
            undo_status: "final".into(),
        })
    }

    pub fn submissions(&self, account: &str) -> Result<Vec<SubmissionRow>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT id, identity_id, email_id, thread_id, envelope, send_at, undo_status FROM submissions \
                 WHERE account_id = ?1 ORDER BY send_at DESC",
            )?;
            let v = st.query_map([account], row)?.collect::<rusqlite::Result<_>>()?;
            Ok(v)
        })
    }
}
