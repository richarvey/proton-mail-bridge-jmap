// SPDX-License-Identifier: AGPL-3.0-or-later
//! Identities: one per Proton address that may send.

use rusqlite::{Row, params};
use serde::Serialize;

use crate::changes::{Op, kind, record};
use crate::{Result, Store, new_id};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct IdentityRow {
    pub id: String,
    pub proton_id: String,
    pub email: String,
    pub name: String,
    pub may_send: bool,
    pub sort_order: i64,
}

#[derive(Debug, Clone)]
pub struct IdentityUpsert {
    pub proton_id: String,
    pub email: String,
    pub name: String,
    pub may_send: bool,
    pub sort_order: i64,
}

fn row(r: &Row<'_>) -> rusqlite::Result<IdentityRow> {
    Ok(IdentityRow {
        id: r.get(0)?,
        proton_id: r.get(1)?,
        email: r.get(2)?,
        name: r.get(3)?,
        may_send: r.get(4)?,
        sort_order: r.get(5)?,
    })
}

impl Store {
    /// Replaces the identity set with `list`, recording only real changes.
    pub fn sync_identities(&self, account: &str, list: &[IdentityUpsert]) -> Result<()> {
        self.tx(|t| {
            let current: Vec<IdentityRow> = {
                let mut st = t.prepare(
                    "SELECT id, proton_id, email, name, may_send, sort_order FROM identities WHERE account_id = ?1",
                )?;
                st.query_map([account], row)?.collect::<rusqlite::Result<_>>()?
            };
            for cur in &current {
                if !list.iter().any(|i| i.proton_id == cur.proton_id) {
                    t.execute("DELETE FROM identities WHERE account_id = ?1 AND id = ?2", params![account, cur.id])?;
                    record(t, account, kind::IDENTITY, &cur.id, Op::Destroyed)?;
                }
            }
            for i in list {
                match current.iter().find(|c| c.proton_id == i.proton_id) {
                    Some(c) => {
                        if c.email != i.email || c.name != i.name || c.may_send != i.may_send || c.sort_order != i.sort_order {
                            t.execute(
                                "UPDATE identities SET email = ?3, name = ?4, may_send = ?5, sort_order = ?6 \
                                 WHERE account_id = ?1 AND id = ?2",
                                params![account, c.id, i.email, i.name, i.may_send, i.sort_order],
                            )?;
                            record(t, account, kind::IDENTITY, &c.id, Op::Updated)?;
                        }
                    }
                    None => {
                        let id = new_id('I');
                        t.execute(
                            "INSERT INTO identities(account_id, id, proton_id, email, name, may_send, sort_order) \
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                            params![account, id, i.proton_id, i.email, i.name, i.may_send, i.sort_order],
                        )?;
                        record(t, account, kind::IDENTITY, &id, Op::Created)?;
                    }
                }
            }
            Ok(())
        })
    }

    pub fn identities(&self, account: &str) -> Result<Vec<IdentityRow>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT id, proton_id, email, name, may_send, sort_order FROM identities \
                 WHERE account_id = ?1 ORDER BY sort_order",
            )?;
            let v = st
                .query_map([account], row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(v)
        })
    }
}
