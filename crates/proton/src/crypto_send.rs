// SPDX-License-Identifier: AGPL-3.0-or-later
// Package encryption follows go-proton-api `message_send_types.go` (`encSplit`,
// `AddTextPackage`, `AddMIMEPackage`) and `attachment.go` (MIT, © 2020 James Houlahan).
//! Send-side crypto: split body encryption, per-recipient key packets, attachments.

use proton_crypto::crypto::{
    DataEncoding, Decryptor, DecryptorSync, Encryptor, EncryptorSync, PGPMessage, PGPProviderSync,
    SessionKeyAlgorithm, Signer, SignerSync, VerifiedData,
};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::crypto::Keyring;
use crate::error::{Error, Result};

/// Facts about a recipient public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    pub fingerprint: String,
    pub can_encrypt: bool,
}

/// A session key as raw bytes plus Proton's algorithm name (`aes256`, `aes128`).
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct RawSessionKey {
    pub key: Vec<u8>,
    #[zeroize(skip)]
    pub algorithm: String,
}

impl std::fmt::Debug for RawSessionKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RawSessionKey({}, [redacted])", self.algorithm)
    }
}

/// Body encrypted once with a fresh session key (and signed inline by the sender).
pub struct SplitBody {
    pub data_packet: Vec<u8>,
    pub session_key: RawSessionKey,
}

/// An attachment ready for `POST /mail/v4/attachments`.
pub struct EncryptedAttachment {
    pub key_packets: Vec<u8>,
    pub data_packet: Vec<u8>,
    pub signature: Vec<u8>,
    pub session_key: RawSessionKey,
}

fn algo_name(a: SessionKeyAlgorithm) -> String {
    match a {
        SessionKeyAlgorithm::Aes128 => "aes128".into(),
        _ => "aes256".into(),
    }
}

fn algo_from(name: &str) -> SessionKeyAlgorithm {
    match name {
        "aes128" => SessionKeyAlgorithm::Aes128,
        _ => SessionKeyAlgorithm::Aes256,
    }
}

/// Operations needed to build Proton send packages.
pub trait SendCrypto: Send + Sync {
    /// Encrypts and signs `body` with a new session key; returns the data packet.
    fn encrypt_body(&self, address_id: &str, body: &[u8]) -> Result<SplitBody>;
    /// Encrypts a session key to a public key (armored or binary); returns key packets.
    fn encrypt_session_key_to(&self, public_key: &[u8], sk: &RawSessionKey) -> Result<Vec<u8>>;
    /// Fingerprint and current encryption capability of a public key, if it parses.
    fn key_info(&self, public_key: &[u8]) -> Option<KeyInfo>;
    /// Encrypts and signs an attachment for upload.
    fn encrypt_attachment(&self, address_id: &str, data: &[u8]) -> Result<EncryptedAttachment>;
    /// Decrypts attachment key packets (base64) to the session key.
    fn attachment_session_key(
        &self,
        address_id: &str,
        key_packets_b64: &str,
    ) -> Result<RawSessionKey>;
    /// Encrypts and signs to the address's own key, armored (import fallback).
    fn encrypt_and_sign_armored(&self, address_id: &str, data: &[u8]) -> Result<String>;
    /// The armored public key of the address's primary key.
    fn address_public_key(&self, address_id: &str) -> Result<String>;
    /// Decrypts a split message (key packets + data packet) with this
    /// account's keys. Used to self-check packages and in tests.
    fn decrypt_split(
        &self,
        address_id: &str,
        key_packets: &[u8],
        data_packet: &[u8],
    ) -> Result<Vec<u8>>;
    /// Decrypts a data packet with a clear session key (Clear/ClearMIME schemes).
    fn decrypt_with_session_key(&self, sk: &RawSessionKey, data_packet: &[u8]) -> Result<Vec<u8>>;
    /// Verifies (and if needed decrypts) a contact card with the user keys.
    /// Returns the vCard text only when the signature checks out.
    fn verified_contact_card(
        &self,
        card_type: u8,
        data: &str,
        signature: Option<&str>,
    ) -> Result<String>;
}

struct Card<'a> {
    kind: u8,
    data: &'a str,
    signature: Option<&'a str>,
}

impl proton_crypto_account::contacts::DecryptableVerifiableCard for Card<'_> {
    fn card_type(&self) -> proton_crypto_account::contacts::ContactCardType {
        use proton_crypto_account::contacts::ContactCardType as T;
        match self.kind {
            1 => T::Encrypted,
            2 => T::Signed,
            3 => T::EncryptedAndSigned,
            _ => T::ClearText,
        }
    }
    fn card_data(&self) -> &[u8] {
        self.data.as_bytes()
    }
    fn card_signature(&self) -> Option<&[u8]> {
        self.signature.map(str::as_bytes)
    }
}

impl<P: PGPProviderSync> Keyring<P> {
    fn primary(
        &self,
        address_id: &str,
    ) -> Result<&proton_crypto_account::keys::UnlockedAddressKey<P>> {
        self.keys_for(address_id)?
            .primary_default()
            .ok_or_else(|| Error::Crypto("address has no primary key".into()))
    }

    fn export_sk(&self, sk: &P::SessionKey) -> Result<RawSessionKey> {
        let (bytes, algo) = self.provider.session_key_export(sk)?;
        Ok(RawSessionKey {
            key: bytes.as_ref().to_vec(),
            algorithm: algo_name(algo),
        })
    }
}

impl<P: PGPProviderSync> SendCrypto for Keyring<P> {
    fn encrypt_body(&self, address_id: &str, body: &[u8]) -> Result<SplitBody> {
        let key = self.primary(address_id)?;
        let sk = self
            .provider
            .session_key_generate(SessionKeyAlgorithm::Aes256)?;
        let msg = self
            .provider
            .new_encryptor()
            .with_session_key_ref(&sk)
            .with_signing_key(&key.private_key)
            .encrypt(body)?;
        Ok(SplitBody {
            data_packet: msg.as_data_packet().to_vec(),
            session_key: self.export_sk(&sk)?,
        })
    }

    fn encrypt_session_key_to(&self, public_key: &[u8], sk: &RawSessionKey) -> Result<Vec<u8>> {
        let pubkey = self
            .provider
            .public_key_import(public_key, DataEncoding::Auto)?;
        let sk = self
            .provider
            .session_key_import(&sk.key, algo_from(&sk.algorithm))?;
        let packets = self
            .provider
            .new_encryptor()
            .with_encryption_key(&pubkey)
            .encrypt_session_key(&sk)?;
        Ok(packets)
    }

    fn key_info(&self, public_key: &[u8]) -> Option<KeyInfo> {
        use proton_crypto::crypto::AccessKeyInfo as _;
        let k = self
            .provider
            .public_key_import(public_key, DataEncoding::Auto)
            .ok()?;
        Some(KeyInfo {
            fingerprint: k.key_fingerprint().to_string().to_ascii_lowercase(),
            can_encrypt: k.can_encrypt(proton_crypto::crypto_clock().unix_time()),
        })
    }

    fn encrypt_attachment(&self, address_id: &str, data: &[u8]) -> Result<EncryptedAttachment> {
        let key = self.primary(address_id)?;
        let signature = self
            .provider
            .new_signer()
            .with_signing_key(&key.private_key)
            .sign_detached(data, DataEncoding::Bytes)?;
        let sk = self
            .provider
            .session_key_generate(SessionKeyAlgorithm::Aes256)?;
        let msg = self
            .provider
            .new_encryptor()
            .with_session_key_ref(&sk)
            .encrypt(data)?;
        let key_packets = self
            .provider
            .new_encryptor()
            .with_encryption_key(&key.public_key)
            .encrypt_session_key(&sk)?;
        Ok(EncryptedAttachment {
            key_packets,
            data_packet: msg.as_data_packet().to_vec(),
            signature,
            session_key: self.export_sk(&sk)?,
        })
    }

    fn attachment_session_key(
        &self,
        address_id: &str,
        key_packets_b64: &str,
    ) -> Result<RawSessionKey> {
        use base64::Engine as _;
        let kp = base64::engine::general_purpose::STANDARD
            .decode(key_packets_b64.trim())
            .map_err(|e| Error::Crypto(format!("key packets: {e}")))?;
        let keys = self.keys_for(address_id)?;
        let sk = self
            .provider
            .new_decryptor()
            .with_decryption_key_refs(keys.as_slice())
            .decrypt_session_key(&kp)?;
        self.export_sk(&sk)
    }

    fn encrypt_and_sign_armored(&self, address_id: &str, data: &[u8]) -> Result<String> {
        let key = self.primary(address_id)?;
        let msg = self
            .provider
            .new_encryptor()
            .with_encryption_key(&key.public_key)
            .with_signing_key(&key.private_key)
            .encrypt(data)?;
        String::from_utf8(msg.armor()?).map_err(|e| Error::Crypto(e.to_string()))
    }

    fn decrypt_split(
        &self,
        address_id: &str,
        key_packets: &[u8],
        data_packet: &[u8],
    ) -> Result<Vec<u8>> {
        let keys = self.keys_for(address_id)?;
        let sk = self
            .provider
            .new_decryptor()
            .with_decryption_key_refs(keys.as_slice())
            .decrypt_session_key(key_packets)?;
        Ok(self
            .provider
            .new_decryptor()
            .with_session_key(sk)
            .decrypt(data_packet, DataEncoding::Bytes)?
            .into_vec())
    }

    fn decrypt_with_session_key(&self, sk: &RawSessionKey, data_packet: &[u8]) -> Result<Vec<u8>> {
        let sk = self
            .provider
            .session_key_import(&sk.key, algo_from(&sk.algorithm))?;
        Ok(self
            .provider
            .new_decryptor()
            .with_session_key(sk)
            .decrypt(data_packet, DataEncoding::Bytes)?
            .into_vec())
    }

    fn verified_contact_card(
        &self,
        card_type: u8,
        data: &str,
        signature: Option<&str>,
    ) -> Result<String> {
        use proton_crypto_account::contacts::DecryptableVerifiableCard;
        let card = Card {
            kind: card_type,
            data,
            signature,
        };
        let out = card
            .decrypt_and_verify_sync(&self.provider, self.user.as_slice(), self.user.as_slice())
            .map_err(|e| Error::Crypto(format!("contact card: {e}")))?;
        String::from_utf8(out).map_err(|e| Error::Crypto(e.to_string()))
    }

    fn address_public_key(&self, address_id: &str) -> Result<String> {
        let key = self.primary(address_id)?;
        let armored = self
            .provider
            .public_key_export(&key.public_key, DataEncoding::Armor)?;
        String::from_utf8(armored.as_ref().to_vec()).map_err(|e| Error::Crypto(e.to_string()))
    }
}
