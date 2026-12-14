// SPDX-License-Identifier: AGPL-3.0-or-later
//! The operator-supplied master key and keys derived from it.

use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{Error, Result};

/// 32-byte master key. Never logged, zeroised on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct MasterKey([u8; 32]);

impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MasterKey([redacted])")
    }
}

impl MasterKey {
    #[must_use]
    pub fn from_bytes(b: [u8; 32]) -> Self {
        Self(b)
    }

    /// Reads a key file holding 32 raw bytes or 64 hex characters.
    pub fn from_key_file(path: &Path) -> Result<Self> {
        let mut raw =
            std::fs::read(path).map_err(|e| Error::Key(format!("cannot read key file: {e}")))?;
        let res = Self::parse(&raw);
        raw.zeroize();
        res
    }

    fn parse(raw: &[u8]) -> Result<Self> {
        if raw.len() == 32 {
            let mut k = [0u8; 32];
            k.copy_from_slice(raw);
            return Ok(Self(k));
        }
        let text = std::str::from_utf8(raw)
            .map_err(|_| Error::Key("key file must be 32 bytes or 64 hex characters".into()))?;
        let mut bytes = hex::decode(text.trim())
            .map_err(|_| Error::Key("key file must be 32 bytes or 64 hex characters".into()))?;
        if bytes.len() != 32 {
            bytes.zeroize();
            return Err(Error::Key(
                "key file must be 32 bytes or 64 hex characters".into(),
            ));
        }
        let mut k = [0u8; 32];
        k.copy_from_slice(&bytes);
        bytes.zeroize();
        Ok(Self(k))
    }

    /// Derives the key from a passphrase with Argon2id. The 16-byte salt is kept
    /// in `salt_path` (created on first use) because the database itself is encrypted.
    pub fn from_passphrase(passphrase: &str, salt_path: &Path) -> Result<Self> {
        if passphrase.len() < 12 {
            return Err(Error::Key(
                "passphrase must be at least 12 characters".into(),
            ));
        }
        let salt = match std::fs::read(salt_path) {
            Ok(s) if s.len() == 16 => s,
            Ok(_) => return Err(Error::Key("salt file is corrupt".into())),
            Err(_) => {
                let s: [u8; 16] = rand::random();
                std::fs::write(salt_path, s)
                    .map_err(|e| Error::Key(format!("cannot write salt file: {e}")))?;
                s.to_vec()
            }
        };
        let params =
            Params::new(64 * 1024, 3, 1, Some(32)).map_err(|e| Error::Key(e.to_string()))?;
        let mut out = [0u8; 32];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(passphrase.as_bytes(), &salt, &mut out)
            .map_err(|e| Error::Key(e.to_string()))?;
        Ok(Self(out))
    }

    /// Generates a fresh random key (for `init` / tests).
    #[must_use]
    pub fn generate() -> Self {
        Self(rand::random())
    }

    #[must_use]
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    pub(crate) fn subkey(&self, label: &str) -> [u8; 32] {
        let hk = Hkdf::<Sha256>::new(Some(b"proton-mail-bridge-jmap v1"), &self.0);
        let mut out = [0u8; 32];
        // 32 bytes is always a valid HKDF-SHA256 output length.
        let _ = hk.expand(label.as_bytes(), &mut out);
        out
    }
}

/// Seals small secrets with XChaCha20-Poly1305 (random 24-byte nonce prefix).
pub(crate) struct Sealer {
    cipher: XChaCha20Poly1305,
}

impl Sealer {
    pub(crate) fn new(key: &MasterKey) -> Self {
        let mut k = key.subkey("secrets");
        let cipher = XChaCha20Poly1305::new((&k).into());
        k.zeroize();
        Self { cipher }
    }

    pub(crate) fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        let nonce: [u8; 24] = rand::random();
        let ct = self
            .cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                chacha20poly1305::aead::Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| Error::Key("sealing failed".into()))?;
        let mut out = nonce.to_vec();
        out.extend(ct);
        Ok(out)
    }

    pub(crate) fn open(&self, sealed: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        if sealed.len() < 24 {
            return Err(Error::Key("sealed value too short".into()));
        }
        let (nonce, ct) = sealed.split_at(24);
        self.cipher
            .decrypt(
                XNonce::from_slice(nonce),
                chacha20poly1305::aead::Payload { msg: ct, aad },
            )
            .map_err(|_| Error::Key("could not open sealed value (wrong key?)".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_round_trip_and_aad_binding() {
        let k = MasterKey::generate();
        let s = Sealer::new(&k);
        let c = s.seal(b"secret", b"acct1").unwrap();
        assert_eq!(s.open(&c, b"acct1").unwrap(), b"secret");
        assert!(s.open(&c, b"acct2").is_err());
        let other = Sealer::new(&MasterKey::generate());
        assert!(other.open(&c, b"acct1").is_err());
    }

    #[test]
    fn parses_hex_key_file() {
        let k = MasterKey::generate();
        let parsed = MasterKey::parse(format!("{}\n", k.to_hex()).as_bytes()).unwrap();
        assert_eq!(parsed.to_hex(), k.to_hex());
        assert!(MasterKey::parse(b"short").is_err());
    }
}
