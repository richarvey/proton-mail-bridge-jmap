// SPDX-License-Identifier: AGPL-3.0-or-later
//! TLS: self-signed certificate kept in the (encrypted) database, or operator files.

use anyhow::{Context, Result};
use pmbj_store::Store;

const CERT_KEY: &str = "tls.self_signed.cert";
const PRIV_KEY: &str = "tls.self_signed.key";
const NAMES_KEY: &str = "tls.self_signed.names";

/// Returns (certificate PEM, private key PEM), generating them if missing or if
/// the requested names changed.
pub fn load_or_create_self_signed(
    store: &Store,
    extra_names: &[String],
) -> Result<(String, String)> {
    let mut names = vec![
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
        "::1".to_owned(),
    ];
    names.extend(
        extra_names
            .iter()
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty()),
    );
    names.sort();
    names.dedup();
    let wanted = names.join(",");
    if let (Some(c), Some(k), Some(n)) = (
        store.kv_get(CERT_KEY)?,
        store.kv_get(PRIV_KEY)?,
        store.kv_get(NAMES_KEY)?,
    ) && (extra_names.is_empty() || n == wanted.as_bytes())
    {
        return Ok((String::from_utf8(c)?, String::from_utf8(k)?));
    }
    let ck = rcgen::generate_simple_self_signed(names)
        .context("generating a self-signed certificate")?;
    let cert = ck.cert.pem();
    let key = ck.signing_key.serialize_pem();
    store.kv_set(CERT_KEY, cert.as_bytes())?;
    store.kv_set(PRIV_KEY, key.as_bytes())?;
    store.kv_set(NAMES_KEY, wanted.as_bytes())?;
    tracing::info!("generated a new self-signed TLS certificate");
    Ok((cert, key))
}
