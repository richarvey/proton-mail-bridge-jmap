// SPDX-License-Identifier: AGPL-3.0-or-later
//! Data directory, master key, store and engine construction.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use pmbj_engine::Engine;
use pmbj_store::{MasterKey, Store};

use crate::Cli;

pub fn init_logging(filter: &str) {
    let env = tracing_subscriber::EnvFilter::try_new(filter)
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(env)
        .with_target(false)
        .try_init();
}

pub fn data_dir(cli: &Cli) -> Result<PathBuf> {
    match &cli.data_dir {
        Some(d) => Ok(d.clone()),
        None => pmbj_server::default_data_dir(),
    }
}

fn ensure_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Default key file location inside the data directory.
pub fn default_key_file(dir: &Path) -> PathBuf {
    dir.join("master.key")
}

pub fn master_key(cli: &Cli, dir: &Path) -> Result<MasterKey> {
    if let Some(f) = &cli.key_file {
        return Ok(MasterKey::from_key_file(f)?);
    }
    if let Ok(p) = std::env::var("PMBJ_PASSPHRASE") {
        return Ok(MasterKey::from_passphrase(
            &p,
            &dir.join("passphrase.salt"),
        )?);
    }
    let f = default_key_file(dir);
    if f.exists() {
        return Ok(MasterKey::from_key_file(&f)?);
    }
    // The desktop app keeps its key in the OS keychain.
    #[cfg(feature = "keychain")]
    if let Some(key) = pmbj_keychain::stored_key()? {
        return Ok(key);
    }
    bail!(
        "no master key: run `{}`, or set PMBJ_KEY_FILE or PMBJ_PASSPHRASE",
        pmbj_common::cli_command("init")
    )
}

/// Writes a new random key file (0600). Refuses to overwrite.
pub fn create_key_file(path: &Path) -> Result<()> {
    if path.exists() {
        bail!(
            "{} already exists; refusing to overwrite it",
            path.display()
        );
    }
    let key = MasterKey::generate();
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(key.to_hex().as_bytes())?;
    }
    #[cfg(not(unix))]
    std::fs::write(path, key.to_hex())?;
    Ok(())
}

pub fn open_store(cli: &Cli) -> Result<(PathBuf, Arc<Store>)> {
    let dir = data_dir(cli)?;
    ensure_dir(&dir)?;
    let key = master_key(cli, &dir)?;
    let store = Store::open(&dir.join("data.db"), &key).context("opening the database")?;
    Ok((dir, Arc::new(store)))
}

pub fn engine(cli: &Cli, store: Arc<Store>) -> Arc<Engine> {
    pmbj_server::engine(store, &cli.proton_api_url, cli.app_version.clone())
}

pub fn init(cli: &Cli) -> Result<()> {
    let dir = data_dir(cli)?;
    ensure_dir(&dir)?;
    let key = cli
        .key_file
        .clone()
        .unwrap_or_else(|| default_key_file(&dir));
    create_key_file(&key)?;
    println!("Created {}.", key.display());
    println!("Keep this file safe: without it the database cannot be opened.");
    println!("For Docker, mount it as a secret and set PMBJ_KEY_FILE.");
    Ok(())
}
