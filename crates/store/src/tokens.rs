// SPDX-License-Identifier: AGPL-3.0-or-later
//! JMAP bearer tokens: random, checked by SHA-256 hash, with a sealed
//! copy so the dashboard can show them again (ADR 0009).

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{Error, Result, Store, new_id, now};

/// Prefix that makes tokens recognisable (e.g. by secret scanners).
pub const TOKEN_PREFIX: &str = "pmbj_";

#[derive(Debug, Clone, Serialize)]
pub struct TokenInfo {
    pub id: String,
    pub account_id: String,
    pub account_email: String,
    pub name: String,
    pub created_at: i64,
    pub last_used: Option<i64>,
    pub expires_at: Option<i64>,
    pub revoked: bool,
    /// [`Store::reveal_token`] can return the token.
    pub revealable: bool,
}

fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

impl Store {
    /// Creates a token for one account. Returns its info and the plaintext,
    /// which is stored only sealed (see [`Store::reveal_token`]).
    pub fn create_token(
        &self,
        account_id: &str,
        name: &str,
        expires_days: Option<u32>,
    ) -> Result<(TokenInfo, String)> {
        if name.trim().is_empty() || name.len() > 100 {
            return Err(Error::Invalid("token name must be 1-100 characters".into()));
        }
        let secret: [u8; 32] = rand::random();
        let plaintext = format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(secret));
        let id = new_id('T');
        let created = now();
        let expires = expires_days.map(|d| created + i64::from(d) * 86_400);
        let sealed = self.seal(plaintext.as_bytes(), &id)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO tokens(id, account_id, name, hash, created_at, expires_at, sealed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, account_id, name.trim(), hash(&plaintext), created, expires, sealed],
            )?;
            Ok(())
        })?;
        let info = self
            .tokens(None)?
            .into_iter()
            .find(|t| t.id == id)
            .ok_or(Error::NotFound)?;
        Ok((info, plaintext))
    }

    /// Returns the account a valid token grants access to, and records its use.
    /// Lookup is by hash (an indexed equality on a SHA-256 of a 256-bit secret),
    /// so timing reveals nothing useful about other tokens.
    pub fn verify_token(&self, plaintext: &str) -> Result<Option<String>> {
        if !plaintext.starts_with(TOKEN_PREFIX) {
            return Ok(None);
        }
        let h = hash(plaintext);
        let t = now();
        self.with(|c| {
            let found: Option<(String, String)> = c
                .query_row(
                    "SELECT id, account_id FROM tokens WHERE hash = ?1 AND revoked = 0 \
                     AND (expires_at IS NULL OR expires_at > ?2)",
                    params![h, t],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((id, account)) = found {
                c.execute(
                    "UPDATE tokens SET last_used = ?2 WHERE id = ?1",
                    params![id, t],
                )?;
                return Ok(Some(account));
            }
            Ok(None)
        })
    }

    pub fn tokens(&self, account_id: Option<&str>) -> Result<Vec<TokenInfo>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT t.id, t.account_id, a.email, t.name, t.created_at, t.last_used, t.expires_at, t.revoked, t.sealed IS NOT NULL \
                 FROM tokens t JOIN accounts a ON a.id = t.account_id \
                 WHERE (?1 IS NULL OR t.account_id = ?1) ORDER BY t.created_at",
            )?;
            let v = st
                .query_map([account_id], |r| {
                    Ok(TokenInfo {
                        id: r.get(0)?,
                        account_id: r.get(1)?,
                        account_email: r.get(2)?,
                        name: r.get(3)?,
                        created_at: r.get(4)?,
                        last_used: r.get(5)?,
                        expires_at: r.get(6)?,
                        revoked: r.get(7)?,
                        revealable: r.get(8)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
        })
    }

    /// The token itself, to show to its owner again. `None` if it is unknown,
    /// revoked, or was created before sealed copies were kept.
    pub fn reveal_token(&self, id: &str) -> Result<Option<String>> {
        let sealed: Option<Vec<u8>> = self.with(|c| {
            Ok(c.query_row(
                "SELECT sealed FROM tokens WHERE id = ?1 AND revoked = 0",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
        })?;
        let Some(sealed) = sealed else {
            return Ok(None);
        };
        String::from_utf8(self.unseal(&sealed, id)?)
            .map(Some)
            .map_err(|_| Error::Key("sealed token is not text".into()))
    }

    /// Revokes a token by id and deletes its sealed copy. Returns false if there was no such token.
    pub fn revoke_token(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE tokens SET revoked = 1, sealed = NULL WHERE id = ?1",
                [id],
            )? > 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::test_util::store;

    #[test]
    fn token_lifecycle() {
        let s = store();
        let a = s.upsert_account("a@proton.me", "u1", "A").unwrap();
        let (info, plain) = s.create_token(&a.id, "laptop", None).unwrap();
        assert!(plain.starts_with("pmbj_"));
        assert_eq!(
            s.verify_token(&plain).unwrap().as_deref(),
            Some(a.id.as_str())
        );
        assert_eq!(s.verify_token("pmbj_nope").unwrap(), None);
        assert!(s.revoke_token(&info.id).unwrap());
        assert_eq!(s.verify_token(&plain).unwrap(), None);
    }

    #[test]
    fn token_can_be_revealed_until_revoked() {
        let s = store();
        let a = s.upsert_account("a@proton.me", "u1", "A").unwrap();
        let (info, plain) = s.create_token(&a.id, "laptop", None).unwrap();
        assert!(info.revealable);
        assert_eq!(s.reveal_token(&info.id).unwrap(), Some(plain.clone()));
        let sealed: Vec<u8> = s
            .with(|c| Ok(c.query_row("SELECT sealed FROM tokens", [], |r| r.get(0))?))
            .unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"pmbj_"));
        s.revoke_token(&info.id).unwrap();
        assert_eq!(s.reveal_token(&info.id).unwrap(), None);
        assert!(!s.tokens(None).unwrap()[0].revealable);
        assert_eq!(s.reveal_token("nope").unwrap(), None);
    }

    #[test]
    fn older_tokens_survive_the_upgrade_but_cannot_be_revealed() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
        c.execute_batch(
            "PRAGMA user_version = 1; \
             INSERT INTO accounts(id, email, proton_user_id, created_at) VALUES ('a', 'a@x', 'u', 1); \
             INSERT INTO tokens(id, account_id, name, hash, created_at) VALUES ('t', 'a', 'old', x'00', 1);",
        )
        .unwrap();
        crate::migrate(&c).unwrap();
        let sealed: Option<Vec<u8>> = c
            .query_row("SELECT sealed FROM tokens WHERE id = 't'", [], |r| r.get(0))
            .unwrap();
        assert!(sealed.is_none());
    }

    #[test]
    fn expired_token_is_refused() {
        let s = store();
        let a = s.upsert_account("a@proton.me", "u1", "A").unwrap();
        let (info, plain) = s.create_token(&a.id, "old", Some(1)).unwrap();
        s.with(|c| {
            c.execute("UPDATE tokens SET expires_at = 1 WHERE id = ?1", [&info.id])?;
            Ok(())
        })
        .unwrap();
        assert_eq!(s.verify_token(&plain).unwrap(), None);
    }
}
