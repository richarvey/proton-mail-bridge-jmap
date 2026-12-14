// SPDX-License-Identifier: AGPL-3.0-or-later
//! Per-recipient send preferences. Behaviour follows Proton Bridge's decision
//! table (`internal/services/smtp/smtp_prefs.go`, GPL-3.0), reimplemented here
//! from its documented behaviour; see docs/research/03-bridge-send-sync.md §A.2.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use pmbj_proton::api_send::scheme;

/// Settings a contact's signed vCard can carry for one email address.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactSettings {
    pub encrypt: Option<bool>,
    pub encrypt_untrusted: Option<bool>,
    pub sign: Option<bool>,
    /// `pgp-mime` or `pgp-inline`.
    pub scheme: Option<String>,
    pub mime_type: Option<String>,
    /// Pinned public keys (binary OpenPGP).
    pub keys: Vec<Vec<u8>>,
}

/// Unfolds a vCard and returns the settings in the group whose EMAIL is `email`.
#[must_use]
pub fn parse_vcard(vcard: &str, email: &str) -> ContactSettings {
    let mut lines: Vec<String> = Vec::new();
    for raw in vcard.split('\n') {
        let raw = raw.trim_end_matches('\r');
        if (raw.starts_with(' ') || raw.starts_with('\t')) && !lines.is_empty() {
            if let Some(last) = lines.last_mut() {
                last.push_str(&raw[1..]);
            }
        } else {
            lines.push(raw.to_owned());
        }
    }
    let parsed: Vec<(Option<String>, String, String)> = lines
        .iter()
        .filter_map(|l| {
            let (left, value) = l.split_once(':')?;
            let name_part = left.split(';').next()?;
            let (group, name) = match name_part.split_once('.') {
                Some((g, n)) => (Some(g.to_ascii_lowercase()), n.to_ascii_uppercase()),
                None => (None, name_part.to_ascii_uppercase()),
            };
            Some((group, name, value.to_owned()))
        })
        .collect();
    let group = parsed
        .iter()
        .find(|(_, n, v)| n == "EMAIL" && v.trim().eq_ignore_ascii_case(email))
        .and_then(|(g, _, _)| g.clone());
    let Some(group) = group else {
        return ContactSettings::default();
    };
    let mut s = ContactSettings::default();
    let flag = |v: &str| v.trim().eq_ignore_ascii_case("true");
    for (g, n, v) in parsed
        .iter()
        .filter(|(g, _, _)| g.as_deref() == Some(group.as_str()))
    {
        let _ = g;
        match n.as_str() {
            "X-PM-ENCRYPT" => s.encrypt = Some(flag(v)),
            "X-PM-ENCRYPT-UNTRUSTED" => s.encrypt_untrusted = Some(flag(v)),
            "X-PM-SIGN" => s.sign = Some(flag(v)),
            "X-PM-SCHEME" => s.scheme = Some(v.trim().to_ascii_lowercase()),
            "X-PM-MIMETYPE" => s.mime_type = Some(v.trim().to_ascii_lowercase()),
            "KEY" => {
                let data = v.rsplit_once("base64,").map_or(v.as_str(), |(_, d)| d);
                if let Ok(k) = B64.decode(data.trim()) {
                    s.keys.push(k);
                }
            }
            _ => {}
        }
    }
    s
}

/// Inputs to the decision for one recipient.
#[derive(Debug, Clone)]
pub struct PrefInput {
    pub internal: bool,
    /// Usable API keys (binary or armored), best first.
    pub api_keys: Vec<Vec<u8>>,
    pub contact: ContactSettings,
    /// Mail settings: sign external messages by default.
    pub sign_default: bool,
    /// Mail settings: default PGP scheme (8 inline, 16 MIME).
    pub pgp_scheme_default: i64,
    /// MIME type the composer produced (`text/html` or `text/plain`).
    pub composer_mime: String,
}

/// The decision for one recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pref {
    pub encrypt: bool,
    pub sign: bool,
    /// Encryption scheme for the package (1, 4, 8, 16, 32).
    pub scheme: i64,
    /// `text/html`, `text/plain` or `multipart/mixed`.
    pub mime_type: String,
    /// Key to encrypt to, if encrypting.
    pub key: Option<Vec<u8>>,
}

/// `pinned` fingerprints matched against API keys: first API key whose
/// fingerprint is pinned, else the first API key (Bridge `pickSendingKey`).
pub fn pick_key(api_keys: &[(Vec<u8>, String)], pinned_fps: &[String]) -> Option<Vec<u8>> {
    api_keys
        .iter()
        .find(|(_, fp)| pinned_fps.contains(fp))
        .or_else(|| api_keys.first())
        .map(|(k, _)| k.clone())
}

/// Bridge's decision table (`smtp_prefs.go` `build()` and the set* steps).
pub fn decide(input: &PrefInput, key: Option<Vec<u8>>) -> Result<Pref, String> {
    let c = &input.contact;
    let is_inline = |s: &Option<String>, default: i64| match s.as_deref() {
        Some("pgp-inline") => true,
        Some("pgp-mime") => false,
        _ => default == scheme::PGP_INLINE,
    };
    let composer = if input.composer_mime == "text/plain" {
        "text/plain"
    } else {
        "text/html"
    };
    if input.internal {
        let key = key.ok_or("no usable key for this Proton recipient")?;
        let mime = match c.mime_type.as_deref() {
            _ if composer == "text/plain" => "text/plain",
            Some("text/plain") => "text/plain",
            _ => composer,
        };
        return Ok(Pref {
            encrypt: true,
            sign: true,
            scheme: scheme::INTERNAL,
            mime_type: mime.into(),
            key: Some(key),
        });
    }
    let inline = is_inline(&c.scheme, input.pgp_scheme_default);
    let (encrypt, sign, key) = if !input.api_keys.is_empty() {
        let encrypt = c.encrypt_untrusted.unwrap_or(true);
        let sign = encrypt || c.sign.unwrap_or(input.sign_default);
        (encrypt, sign, if encrypt { key } else { None })
    } else {
        let encrypt = c.encrypt.unwrap_or(false);
        if encrypt && key.is_none() {
            return Err("the contact is set to encrypt but has no usable pinned key".into());
        }
        let sign = encrypt || c.sign.unwrap_or(input.sign_default);
        (encrypt, sign, if encrypt { key } else { None })
    };
    let (scheme_v, mime) = match (encrypt, sign) {
        (true, _) if inline => (scheme::PGP_INLINE, "text/plain"),
        (true, _) => (scheme::PGP_MIME, "multipart/mixed"),
        (false, true) if inline => (scheme::CLEAR, "text/plain"),
        (false, true) => (scheme::CLEAR_MIME, "multipart/mixed"),
        (false, false) => {
            let m = match c.mime_type.as_deref() {
                _ if composer == "text/plain" => "text/plain",
                Some("text/plain") => "text/plain",
                _ => composer,
            };
            (scheme::CLEAR, m)
        }
    };
    Ok(Pref {
        encrypt,
        sign,
        scheme: scheme_v,
        mime_type: mime.into(),
        key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(internal: bool, keys: bool) -> PrefInput {
        PrefInput {
            internal,
            api_keys: if keys { vec![b"k".to_vec()] } else { vec![] },
            contact: ContactSettings::default(),
            sign_default: false,
            pgp_scheme_default: scheme::PGP_MIME,
            composer_mime: "text/html".into(),
        }
    }

    #[test]
    fn decision_table_matches_bridge() {
        let p = decide(&input(true, true), Some(b"k".to_vec())).unwrap();
        assert_eq!(
            (p.scheme, p.encrypt, p.sign, p.mime_type.as_str()),
            (scheme::INTERNAL, true, true, "text/html")
        );

        let p = decide(&input(false, true), Some(b"k".to_vec())).unwrap();
        assert_eq!(
            (p.scheme, p.mime_type.as_str()),
            (scheme::PGP_MIME, "multipart/mixed")
        );

        let mut i = input(false, true);
        i.contact.scheme = Some("pgp-inline".into());
        assert_eq!(
            decide(&i, Some(b"k".to_vec())).unwrap().scheme,
            scheme::PGP_INLINE
        );

        let p = decide(&input(false, false), None).unwrap();
        assert_eq!(
            (p.scheme, p.encrypt, p.sign, p.mime_type.as_str()),
            (scheme::CLEAR, false, false, "text/html")
        );

        let mut i = input(false, false);
        i.sign_default = true;
        let p = decide(&i, None).unwrap();
        assert_eq!(
            (p.scheme, p.sign, p.mime_type.as_str()),
            (scheme::CLEAR_MIME, true, "multipart/mixed")
        );

        let mut i = input(false, false);
        i.contact.encrypt = Some(true);
        assert!(
            decide(&i, None).is_err(),
            "encrypt without a pinned key must refuse"
        );

        let mut i = input(false, true);
        i.contact.encrypt_untrusted = Some(false);
        let p = decide(&i, Some(b"k".to_vec())).unwrap();
        assert!(!p.encrypt && p.key.is_none());
    }

    #[test]
    fn parses_signed_vcard_group() {
        let v = "BEGIN:VCARD\r\nVERSION:4.0\r\nITEM1.EMAIL;PREF=1:Alice@Example.org\r\nITEM1.X-PM-ENCRYPT:true\r\n\
                 ITEM1.X-PM-SCHEME:pgp-inline\r\nITEM1.KEY;PREF=1:data:application/pgp-keys;base64,AAEC\r\n Aw==\r\n\
                 ITEM2.EMAIL:bob@example.org\r\nITEM2.X-PM-SIGN:true\r\nEND:VCARD\r\n";
        let s = parse_vcard(v, "alice@example.org");
        assert_eq!(s.encrypt, Some(true));
        assert_eq!(s.scheme.as_deref(), Some("pgp-inline"));
        assert_eq!(s.keys, vec![vec![0, 1, 2, 3]]);
        assert_eq!(s.sign, None);
        assert_eq!(
            parse_vcard(v, "carol@example.org"),
            ContactSettings::default()
        );
    }
}
