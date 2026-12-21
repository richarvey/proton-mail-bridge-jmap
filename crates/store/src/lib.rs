// SPDX-License-Identifier: AGPL-3.0-or-later
//! Persistent state in one SQLCipher-encrypted SQLite file (ADR 0002).

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, Transaction};

pub mod accounts;
pub mod blobs;
pub mod changes;
pub mod emails;
pub mod identities;
pub mod keys;
pub mod mail_query;
pub mod mailboxes;
pub mod search;
pub mod submissions;
pub mod tokens;

pub use keys::MasterKey;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("key error: {0}")]
    Key(String),
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_token_reveal.sql"),
];

/// Handle to the database. Cheap to share behind an `Arc`.
pub struct Store {
    conn: Mutex<Connection>,
    sealer: keys::Sealer,
}

/// Current Unix time in seconds.
#[must_use]
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A new opaque id: a type prefix plus 16 random base-32 characters.
#[must_use]
pub fn new_id(prefix: char) -> String {
    const ALPHABET: &[u8] = b"abcdefghijkmnopqrstuvwxyz23456789";
    let mut s = String::with_capacity(17);
    s.push(prefix);
    for _ in 0..16 {
        s.push(ALPHABET[rand::random::<usize>() % ALPHABET.len()] as char);
    }
    s
}

impl Store {
    /// Opens (creating if needed) the encrypted database at `path`.
    pub fn open(path: &Path, key: &MasterKey) -> Result<Self> {
        let conn = Connection::open(path)?;
        Self::init(conn, key)
    }

    /// An in-memory database, for tests.
    pub fn open_in_memory(key: &MasterKey) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, key)
    }

    fn init(conn: Connection, key: &MasterKey) -> Result<Self> {
        let sql_key = hex::encode(key.subkey("sqlcipher"));
        conn.execute_batch(&format!("PRAGMA key = \"x'{sql_key}'\";"))?;
        // Fails here if the key is wrong.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(|_| Error::Key("cannot open the database: wrong key, or not a database".into()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL; \
             PRAGMA busy_timeout = 5000; PRAGMA secure_delete = ON;",
        )?;
        migrate(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            sealer: keys::Sealer::new(key),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        match self.conn.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Runs `f` with the connection.
    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let c = self.lock();
        f(&c)
    }

    /// Runs `f` in a transaction, committing if it returns `Ok`.
    pub fn tx<T>(&self, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut c = self.lock();
        let tx = c.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        self.with(|c| {
            Ok(
                c.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
                    .optional()?,
            )
        })
    }

    pub fn kv_set(&self, key: &str, value: &[u8]) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![key, value],
            )?;
            Ok(())
        })
    }

    /// Seals a secret bound to `context` (usually an account id).
    pub fn seal(&self, plaintext: &[u8], context: &str) -> Result<Vec<u8>> {
        self.sealer.seal(plaintext, context.as_bytes())
    }

    pub fn unseal(&self, sealed: &[u8], context: &str) -> Result<Vec<u8>> {
        self.sealer.open(sealed, context.as_bytes())
    }
}

fn migrate(conn: &Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate() {
        let version = i as i64 + 1;
        if version > current {
            conn.execute_batch(&format!(
                "BEGIN; {sql}; PRAGMA user_version = {version}; COMMIT;"
            ))?;
            tracing::info!(version, "applied database migration");
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod test_util {
    use super::*;

    pub fn store() -> Store {
        Store::open_in_memory(&MasterKey::generate()).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_key_is_rejected_and_file_is_encrypted() {
        let dir = std::env::temp_dir().join(format!("pmbj-test-{}", new_id('t')));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("data.db");
        let key = MasterKey::generate();
        {
            let s = Store::open(&path, &key).unwrap();
            s.kv_set("hello", b"world").unwrap();
        }
        let head = std::fs::read(&path).unwrap();
        assert!(!head.starts_with(b"SQLite format 3"));
        assert!(Store::open(&path, &MasterKey::generate()).is_err());
        let s = Store::open(&path, &key).unwrap();
        assert_eq!(s.kv_get("hello").unwrap().as_deref(), Some(&b"world"[..]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ids_are_prefixed_and_unique() {
        let a = new_id('M');
        assert!(a.starts_with('M') && a.len() == 17);
        assert_ne!(a, new_id('M'));
    }
}
