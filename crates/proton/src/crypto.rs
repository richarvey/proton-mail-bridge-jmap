// SPDX-License-Identifier: AGPL-3.0-or-later
// Unlock orchestration follows go-proton-api `unlock.go:12-41` and `keyring.go:146-221`
// (MIT, © 2020 James Houlahan); the cryptography itself is proton-crypto-account (MIT).
//! Key unlocking and per-account message crypto.
//!
//! proton-crypto only exposes its pure-Rust provider as `impl PGPProviderSync`,
//! so the provider type cannot be named. Everything generic lives in
//! [`Keyring`]; callers hold it behind the object-safe [`MailCrypto`] trait.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use proton_crypto::crypto::{
    DataEncoding, Decryptor, DecryptorSync, Encryptor, EncryptorSync, PGPMessage, PGPProviderSync,
    VerifiedData,
};
use proton_crypto_account::keys::{
    AddressKeys, ArmoredPrivateKey, EncryptedKeyToken, KeyId, KeyTokenSignature, LockedKey,
    UnlockedAddressKeys, UnlockedUserKeys, UserKeys,
};
use proton_crypto_account::salts::{KeySalt, KeySecret, Salt, Salts};
use secrecy::{ExposeSecret, SecretBox, SecretString};

use crate::error::{Error, Result};
use crate::types::{Address, ApiKey, KeySalt as ApiSalt, User};

/// Derives the key passphrase from the mailbox password and the salt of the
/// primary user key (bcrypt, last 31 bytes; go-proton-api `salt_types.go:17-37`).
pub fn derive_key_passphrase(
    mailbox_password: &SecretString,
    salts: &[ApiSalt],
    user: &User,
) -> Result<SecretBox<Vec<u8>>> {
    let primary = user
        .keys
        .iter()
        .find(|k| k.primary)
        .or_else(|| user.keys.first())
        .ok_or_else(|| Error::Crypto("account has no user keys".into()))?;
    let salts = Salts::new(salts.iter().map(|s| Salt {
        id: KeyId::from(s.id.clone()),
        key_salt: s.key_salt.clone().map(KeySalt::from),
    }));
    let srp = proton_crypto::new_srp_provider();
    let secret = salts
        .salt_for_key(
            &srp,
            &KeyId::from(primary.id.clone()),
            mailbox_password.expose_secret().as_bytes(),
        )
        .map_err(|e| Error::Crypto(format!("key salt: {e}")))?;
    Ok(SecretBox::new(Box::new(secret.as_bytes().to_vec())))
}

fn to_locked(k: &ApiKey) -> LockedKey {
    LockedKey {
        id: KeyId::from(k.id.clone()),
        version: k.version.unwrap_or(3),
        private_key: ArmoredPrivateKey::from(k.private_key.clone()),
        token: k.token.clone().map(EncryptedKeyToken::from),
        signature: k.signature.clone().map(KeyTokenSignature::from),
        activation: None,
        primary: k.primary,
        active: k.active,
        flags: k.flags.map(Into::into),
        recovery_secret: None,
        recovery_secret_signature: None,
        address_forwarding_id: None,
    }
}

/// Crypto operations an account needs, independent of the provider type.
pub trait MailCrypto: Send + Sync {
    /// Decrypts an armored message body addressed to `address_id`.
    fn decrypt_message(&self, address_id: &str, armored: &str) -> Result<Vec<u8>>;
    /// Decrypts an attachment's data packet with its base64 key packets.
    fn decrypt_attachment(
        &self,
        address_id: &str,
        key_packets_b64: &str,
        data: &[u8],
    ) -> Result<Vec<u8>>;
    /// Encrypts `plaintext` to the address's own primary key (draft bodies), armored.
    fn encrypt_to_address(&self, address_id: &str, plaintext: &[u8]) -> Result<String>;
    /// Address ids whose keys unlocked.
    fn address_ids(&self) -> Vec<String>;
    /// Send-side operations (Phase 4).
    fn send(&self) -> &dyn crate::crypto_send::SendCrypto;
}

/// Unlocks user and address keys with the derived key passphrase.
pub fn unlock(
    user: &User,
    addresses: &[Address],
    key_pass: &SecretBox<Vec<u8>>,
) -> Result<Arc<dyn MailCrypto>> {
    let provider = proton_crypto::new_pgp_provider();
    let ring = Keyring::unlock(provider, user, addresses, key_pass)?;
    Ok(Arc::new(ring))
}

pub(crate) struct Keyring<P: PGPProviderSync> {
    pub(crate) provider: P,
    pub(crate) user: UnlockedUserKeys<P>,
    pub(crate) addresses: HashMap<String, UnlockedAddressKeys<P>>,
}

impl<P: PGPProviderSync> Keyring<P> {
    fn unlock(
        provider: P,
        user: &User,
        addresses: &[Address],
        key_pass: &SecretBox<Vec<u8>>,
    ) -> Result<Self> {
        let secret = KeySecret::new(key_pass.expose_secret().clone());
        // Go skips inactive user keys (`keyring.go:152`); the Rust crate does not.
        let user_keys = UserKeys::new(user.keys.iter().filter(|k| k.active).map(to_locked));
        let res = user_keys.unlock(&provider, &secret);
        if res.unlocked_keys.is_empty() {
            return Err(Error::Crypto(
                "could not unlock any user key; the mailbox password may be wrong".into(),
            ));
        }
        let user_unlocked: UnlockedUserKeys<P> = res.unlocked_keys.into();

        let mut map = HashMap::new();
        for addr in addresses {
            let keys = AddressKeys::new(addr.keys.iter().filter(|k| k.active).map(to_locked));
            let r = keys.unlock(&provider, user_unlocked.as_slice(), Some(&secret));
            if !r.failed.is_empty() {
                tracing::warn!(failed = r.failed.len(), "some address keys did not unlock");
            }
            if !r.unlocked_keys.is_empty() {
                map.insert(addr.id.clone(), UnlockedAddressKeys::from(r.unlocked_keys));
            }
        }
        if map.is_empty() {
            return Err(Error::Crypto("no address keys could be unlocked".into()));
        }
        Ok(Self {
            provider,
            user: user_unlocked,
            addresses: map,
        })
    }

    pub(crate) fn keys_for(&self, address_id: &str) -> Result<&UnlockedAddressKeys<P>> {
        self.addresses
            .get(address_id)
            .ok_or_else(|| Error::Crypto("no unlocked keys for this address".into()))
    }

    /// Keys to try for decryption: the address's own first, then all others.
    fn decryption_order(&self, address_id: &str) -> Vec<&UnlockedAddressKeys<P>> {
        let mut v: Vec<_> = self.addresses.get(address_id).into_iter().collect();
        v.extend(
            self.addresses
                .iter()
                .filter(|(k, _)| k.as_str() != address_id)
                .map(|(_, v)| v),
        );
        v
    }
}

impl<P: PGPProviderSync> MailCrypto for Keyring<P> {
    fn decrypt_message(&self, address_id: &str, armored: &str) -> Result<Vec<u8>> {
        let mut last = None;
        for keys in self.decryption_order(address_id) {
            let res = self
                .provider
                .new_decryptor()
                .with_decryption_key_refs(keys.as_slice())
                .decrypt(armored.as_bytes(), DataEncoding::Armor);
            match res {
                Ok(v) => return Ok(v.into_vec()),
                Err(e) => last = Some(e),
            }
        }
        Err(last.map_or_else(|| Error::Crypto("no keys".into()), Error::from))
    }

    fn decrypt_attachment(
        &self,
        address_id: &str,
        key_packets_b64: &str,
        data: &[u8],
    ) -> Result<Vec<u8>> {
        let kp = B64
            .decode(key_packets_b64.trim())
            .map_err(|e| Error::Crypto(format!("attachment key packets: {e}")))?;
        let mut last = None;
        for keys in self.decryption_order(address_id) {
            let sk = match self
                .provider
                .new_decryptor()
                .with_decryption_key_refs(keys.as_slice())
                .decrypt_session_key(&kp)
            {
                Ok(sk) => sk,
                Err(e) => {
                    last = Some(e);
                    continue;
                }
            };
            let out = self
                .provider
                .new_decryptor()
                .with_session_key(sk)
                .decrypt(data, DataEncoding::Bytes)?;
            return Ok(out.into_vec());
        }
        Err(last.map_or_else(|| Error::Crypto("no keys".into()), Error::from))
    }

    fn encrypt_to_address(&self, address_id: &str, plaintext: &[u8]) -> Result<String> {
        let keys = self.keys_for(address_id)?;
        let primary = keys
            .primary_default()
            .ok_or_else(|| Error::Crypto("address has no primary key".into()))?;
        let msg = self
            .provider
            .new_encryptor()
            .with_encryption_key(&primary.public_key)
            .encrypt(plaintext)?;
        let armored = msg.armor()?;
        String::from_utf8(armored).map_err(|e| Error::Crypto(e.to_string()))
    }

    fn address_ids(&self) -> Vec<String> {
        self.addresses.keys().cloned().collect()
    }

    fn send(&self) -> &dyn crate::crypto_send::SendCrypto {
        self
    }
}
