// SPDX-License-Identifier: AGPL-3.0-or-later
//! Data directory, master key, store and engine construction.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use pmbj_engine::{Engine, EngineConfig};
use pmbj_proton::ProtonConfig;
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
    if let Some(d) = &cli.data_dir {
        return Ok(d.clone());
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .context("cannot find a data directory; pass --data-dir")?;
    Ok(base.join(pmbj_common::APP_NAME))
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
    bail!(
        "no master key: run `{} init`, or set PMBJ_KEY_FILE or PMBJ_PASSPHRASE",
        pmbj_common::APP_NAME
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
    let proton = ProtonConfig {
        base_url: cli.proton_api_url.clone(),
        app_version: cli
            .app_version
            .clone()
            .unwrap_or_else(pmbj_common::default_app_version),
        ..ProtonConfig::default()
    };
    Engine::new(
        store,
        EngineConfig {
            proton,
            ..EngineConfig::default()
        },
    )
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
