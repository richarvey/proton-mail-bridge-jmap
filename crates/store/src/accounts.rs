// SPDX-License-Identifier: AGPL-3.0-or-later
//! Proton accounts and their sealed secrets.

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{Error, Result, Store, new_id, now};

#[derive(Debug, Clone, Serialize)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub proton_user_id: String,
    pub display_name: String,
    pub status: String,
    pub status_detail: String,
    pub event_id: Option<String>,
    pub sync_labels: bool,
    pub sync_messages: bool,
    pub sync_cursor: Option<String>,
    pub last_event_at: Option<i64>,
    pub last_sync_at: Option<i64>,
    pub created_at: i64,
}

/// Secrets needed to resume a Proton session without the password.
#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct AccountSecrets {
    pub uid: String,
    pub access_token: String,
    pub refresh_token: String,
    /// Salted key passphrase (bcrypt output), as Bridge's vault keeps `KeyPass`.
    pub key_pass: Vec<u8>,
}

impl std::fmt::Debug for AccountSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AccountSecrets([redacted])")
    }
}

const COLS: &str = "id, email, proton_user_id, display_name, status, status_detail, event_id, \
                    sync_labels, sync_messages, sync_cursor, last_event_at, last_sync_at, created_at";

fn row(r: &Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: r.get(0)?,
        email: r.get(1)?,
        proton_user_id: r.get(2)?,
        display_name: r.get(3)?,
        status: r.get(4)?,
        status_detail: r.get(5)?,
        event_id: r.get(6)?,
        sync_labels: r.get(7)?,
        sync_messages: r.get(8)?,
        sync_cursor: r.get(9)?,
        last_event_at: r.get(10)?,
        last_sync_at: r.get(11)?,
        created_at: r.get(12)?,
    })
}

impl Store {
    /// Creates the account, or returns the existing one with the same email.
    pub fn upsert_account(
        &self,
        email: &str,
        proton_user_id: &str,
        display_name: &str,
    ) -> Result<Account> {
        if let Some(a) = self.account_by_email(email)? {
            self.with(|c| {
                c.execute(
                    "UPDATE accounts SET proton_user_id = ?2, display_name = ?3, status = 'active', status_detail = '' WHERE id = ?1",
                    params![a.id, proton_user_id, display_name],
                )?;
                Ok(())
            })?;
            return self.account(&a.id);
        }
        let id = new_id('A');
        self.with(|c| {
            c.execute(
                "INSERT INTO accounts(id, email, proton_user_id, display_name, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, email, proton_user_id, display_name, now()],
            )?;
            Ok(())
        })?;
        self.account(&id)
    }

    pub fn account(&self, id: &str) -> Result<Account> {
        self.with(|c| {
            c.query_row(
                &format!("SELECT {COLS} FROM accounts WHERE id = ?1"),
                [id],
                row,
            )
            .optional()?
            .ok_or(Error::NotFound)
        })
    }

    pub fn account_by_email(&self, email: &str) -> Result<Option<Account>> {
        self.with(|c| {
            Ok(c.query_row(
                &format!("SELECT {COLS} FROM accounts WHERE email = ?1"),
                [email],
                row,
            )
            .optional()?)
        })
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        self.with(|c| {
            let mut st = c.prepare(&format!("SELECT {COLS} FROM accounts ORDER BY created_at"))?;
            let v = st
                .query_map([], row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
        })
    }

    pub fn delete_account(&self, id: &str) -> Result<()> {
        self.tx(|t| {
            t.execute("DELETE FROM changelog WHERE account_id = ?1", [id])?;
            t.execute("DELETE FROM sent_recorder WHERE account_id = ?1", [id])?;
            t.execute(
                "DELETE FROM email_fts WHERE rowid IN (SELECT rowid_ FROM emails WHERE account_id = ?1)",
                [id],
            )?;
            t.execute(
                "DELETE FROM fts_indexed WHERE email_rowid IN (SELECT rowid_ FROM emails WHERE account_id = ?1)",
                [id],
            )?;
            t.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn set_account_status(&self, id: &str, status: &str, detail: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE accounts SET status = ?2, status_detail = ?3 WHERE id = ?1",
                params![id, status, detail],
            )?;
            Ok(())
        })
    }

    pub fn save_secrets(&self, id: &str, secrets: &AccountSecrets) -> Result<()> {
        let mut json = serde_json::to_vec(secrets).map_err(|e| Error::Invalid(e.to_string()))?;
        let sealed = self.seal(&json, id);
        json.zeroize();
        let sealed = sealed?;
        self.with(|c| {
            c.execute(
                "UPDATE accounts SET secrets = ?2 WHERE id = ?1",
                params![id, sealed],
            )?;
            Ok(())
        })
    }

    pub fn load_secrets(&self, id: &str) -> Result<Option<AccountSecrets>> {
        let sealed: Option<Vec<u8>> = self.with(|c| {
            Ok(
                c.query_row("SELECT secrets FROM accounts WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()?
                .flatten(),
            )
        })?;
        let Some(sealed) = sealed else {
            return Ok(None);
        };
        let mut json = self.unseal(&sealed, id)?;
        let s = serde_json::from_slice(&json).map_err(|e| Error::Invalid(e.to_string()));
        json.zeroize();
        Ok(Some(s?))
    }

    pub fn clear_secrets(&self, id: &str) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE accounts SET secrets = NULL WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn set_event_id(&self, id: &str, event_id: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE accounts SET event_id = ?2, last_event_at = ?3 WHERE id = ?1",
                params![id, event_id, now()],
            )?;
            Ok(())
        })
    }

    /// Records sync progress (Bridge-style checkpoints, `vault/types_user.go:67-76`).
    pub fn set_sync_progress(
        &self,
        id: &str,
        labels: bool,
        messages: bool,
        cursor: Option<&str>,
    ) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE accounts SET sync_labels = ?2, sync_messages = ?3, sync_cursor = ?4, last_sync_at = ?5 WHERE id = ?1",
                params![id, labels, messages, cursor, now()],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::test_util::store;

    use super::*;

    #[test]
    fn secrets_round_trip_bound_to_account() {
        let s = store();
        let a = s.upsert_account("a@proton.me", "u1", "A").unwrap();
        let b = s.upsert_account("b@proton.me", "u2", "B").unwrap();
        let sec = AccountSecrets {
            uid: "uid".into(),
            access_token: "acc".into(),
            refresh_token: "ref".into(),
            key_pass: vec![1, 2, 3],
        };
        s.save_secrets(&a.id, &sec).unwrap();
        assert_eq!(s.load_secrets(&a.id).unwrap().unwrap().refresh_token, "ref");
        assert!(s.load_secrets(&b.id).unwrap().is_none());
        // Same email returns the same account.
        assert_eq!(s.upsert_account("A@proton.me", "u1", "A").unwrap().id, a.id);
        assert_eq!(s.accounts().unwrap().len(), 2);
    }
}
