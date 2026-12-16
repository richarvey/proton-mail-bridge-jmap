// SPDX-License-Identifier: AGPL-3.0-or-later
//! The database master key in the OS keychain (macOS Keychain, Windows
//! Credential Manager, Linux Secret Service).
//!
//! The desktop app calls [`master_key`], which creates the key on first run
//! and falls back to a 0600 key file in the data directory when no keychain
//! is available; it honours PMBJ_KEY_FILE / PMBJ_PASSPHRASE when set. The CLI
//! calls [`stored_key`], which only reads, so a shell command can open the
//! database the desktop app made.

use std::path::Path;

use anyhow::{Context, Result};
use pmbj_store::MasterKey;

const SERVICE: &str = pmbj_common::APP_NAME;
const USER: &str = "database-master-key";

/// Where the key came from, for the status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Keychain,
    KeyFile,
    Environment,
}

fn from_hex(s: &str) -> Result<MasterKey> {
    let s = s.trim();
    anyhow::ensure!(
        s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()),
        "stored key is malformed"
    );
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)?;
    }
    Ok(MasterKey::from_bytes(k))
}

fn file_key(dir: &Path) -> Result<MasterKey> {
    let path = dir.join("master.key");
    if !path.exists() {
        let key = MasterKey::generate();
        write_private(&path, key.to_hex().as_bytes())?;
        tracing::warn!(
            "no OS keychain available; stored the database key in {}",
            path.display()
        );
    }
    Ok(MasterKey::from_key_file(&path)?)
}

fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(data)?;
    }
    #[cfg(not(unix))]
    std::fs::write(path, data)?;
    Ok(())
}

fn entry() -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, USER)
}

/// The key the desktop app keeps in the OS keychain, if there is one. Never
/// creates a key. `Ok(None)` means no keychain entry (or no keychain at all,
/// which is logged at debug level: a server has none).
pub fn stored_key() -> Result<Option<MasterKey>> {
    let entry = match entry() {
        Ok(e) => e,
        Err(e) => {
            tracing::debug!(error = %e, "OS keychain unavailable");
            return Ok(None);
        }
    };
    match entry.get_password() {
        Ok(hex) => Ok(Some(
            from_hex(&hex).context("reading the key from the OS keychain")?,
        )),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => {
            tracing::debug!(error = %e, "OS keychain unavailable");
            Ok(None)
        }
    }
}

/// Returns the master key, creating and storing one on first run.
pub fn master_key(data_dir: &Path) -> Result<(MasterKey, Source)> {
    if let Ok(f) = std::env::var("PMBJ_KEY_FILE") {
        return Ok((
            MasterKey::from_key_file(Path::new(&f))?,
            Source::Environment,
        ));
    }
    if let Ok(p) = std::env::var("PMBJ_PASSPHRASE") {
        return Ok((
            MasterKey::from_passphrase(&p, &data_dir.join("passphrase.salt"))?,
            Source::Environment,
        ));
    }
    // An existing key file wins, so a database created by the CLI keeps working.
    if data_dir.join("master.key").exists() {
        return Ok((file_key(data_dir)?, Source::KeyFile));
    }
    let entry = match entry() {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(error = %e, "OS keychain unavailable");
            return Ok((file_key(data_dir)?, Source::KeyFile));
        }
    };
    match entry.get_password() {
        Ok(hex) => Ok((
            from_hex(&hex).context("reading the key from the OS keychain")?,
            Source::Keychain,
        )),
        Err(keyring::Error::NoEntry) => {
            anyhow::ensure!(
                !data_dir.join("data.db").exists(),
                "a database exists but its key is not in the keychain; set PMBJ_KEY_FILE to its key file"
            );
            let key = MasterKey::generate();
            match entry.set_password(&key.to_hex()) {
                Ok(()) => Ok((key, Source::Keychain)),
                Err(e) => {
                    tracing::warn!(error = %e, "could not write to the OS keychain");
                    Ok((file_key(data_dir)?, Source::KeyFile))
                }
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "OS keychain unavailable");
            Ok((file_key(data_dir)?, Source::KeyFile))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let k = MasterKey::generate();
        assert_eq!(from_hex(&k.to_hex()).unwrap().to_hex(), k.to_hex());
        assert!(from_hex("zz").is_err());
    }
}
