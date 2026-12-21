// SPDX-License-Identifier: AGPL-3.0-or-later
//! The engine: per-account Proton sessions, sync, event loop, write-through and send.
//!
//! Behaviour (sync stages, event order, label semantics) follows Proton Bridge;
//! the code is written from scratch against go-proton-api's API shapes.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use pmbj_proton::ProtonConfig;
use pmbj_store::Store;
use tokio::sync::{RwLock, broadcast};

pub mod account;
pub mod body;
pub mod compose;
pub mod convert;
pub mod events;
pub mod login;
pub mod rfc822;
pub mod send;
pub mod send_prefs;
pub mod sync;
pub mod write;

pub use account::Account;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Proton(#[from] pmbj_proton::Error),
    #[error(transparent)]
    Store(#[from] pmbj_store::Error),
    #[error("account is not connected: {0}")]
    NotConnected(String),
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub proton: ProtonConfig,
    /// Base interval between event polls; up to the same again is added as jitter.
    pub poll_interval: Duration,
    /// Metadata page size during initial sync (Bridge uses 128).
    pub sync_page_size: usize,
    /// Fetch and index bodies in the background so search covers old mail.
    pub index_bodies: bool,
    /// Delay before background indexing starts, and between idle passes.
    pub index_delay: Duration,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            proton: ProtonConfig::default(),
            poll_interval: Duration::from_secs(20),
            sync_page_size: 128,
            index_bodies: true,
            index_delay: Duration::from_secs(30),
        }
    }
}

/// Shared engine state. Clone the `Arc`.
pub struct Engine {
    store: Arc<Store>,
    cfg: EngineConfig,
    accounts: RwLock<HashMap<String, Arc<Account>>>,
    changes: broadcast::Sender<String>,
}

impl Engine {
    #[must_use]
    pub fn new(store: Arc<Store>, cfg: EngineConfig) -> Arc<Self> {
        let (changes, _) = broadcast::channel(256);
        Arc::new(Self {
            store,
            cfg,
            accounts: RwLock::new(HashMap::new()),
            changes,
        })
    }

    #[must_use]
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    #[must_use]
    pub fn config(&self) -> &EngineConfig {
        &self.cfg
    }

    /// Receives an account id whenever that account's JMAP state may have changed.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.changes.subscribe()
    }

    pub(crate) fn notify(&self, account_id: &str) {
        let _ = self.changes.send(account_id.to_owned());
    }

    /// The running account, if connected.
    pub async fn account(&self, id: &str) -> Result<Arc<Account>> {
        self.accounts
            .read()
            .await
            .get(id)
            .cloned()
            .ok_or_else(|| Error::NotConnected(id.to_owned()))
    }

    /// Connects every stored account that has credentials and starts its tasks.
    /// Called at start-up and periodically, so accounts added by `login` in
    /// another process are picked up.
    pub async fn reconcile(self: &Arc<Self>) -> Result<()> {
        let stored = self.store.accounts()?;
        let running: Vec<String> = self.accounts.read().await.keys().cloned().collect();
        for id in &running {
            if !stored.iter().any(|a| &a.id == id)
                && let Some(a) = self.accounts.write().await.remove(id)
            {
                a.stop();
            }
        }
        for a in stored {
            if running.contains(&a.id) || a.status == "needs_login" {
                continue;
            }
            if self.store.load_secrets(&a.id)?.is_none() {
                continue;
            }
            match Account::connect(self, &a.id).await {
                Ok(acc) => {
                    self.accounts
                        .write()
                        .await
                        .insert(a.id.clone(), acc.clone());
                    acc.start(self.clone());
                }
                Err(e) => {
                    tracing::warn!(account = %a.id, error = %e, "could not connect account");
                    let status = if matches!(e, Error::Proton(pmbj_proton::Error::SessionExpired)) {
                        "needs_login"
                    } else {
                        "error"
                    };
                    self.store
                        .set_account_status(&a.id, status, &e.to_string())?;
                }
            }
        }
        Ok(())
    }

    /// Runs [`reconcile`](Self::reconcile) now and then every `every`.
    pub fn spawn_reconciler(self: &Arc<Self>, every: Duration) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                if let Err(e) = me.reconcile().await {
                    tracing::warn!(error = %e, "account reconcile failed");
                }
                tokio::time::sleep(every).await;
            }
        });
    }

    /// Stops an account's tasks and forgets its connection, keeping its data.
    pub(crate) async fn disconnect(&self, id: &str) {
        if let Some(a) = self.accounts.write().await.remove(id) {
            a.stop();
        }
    }

    /// Removes an account: stops it, logs out of Proton, deletes local data.
    pub async fn remove_account(&self, id: &str) -> Result<()> {
        if let Some(a) = self.accounts.write().await.remove(id) {
            a.stop();
            if let Err(e) = pmbj_proton::auth::logout(&a.http).await {
                tracing::warn!(error = %e, "Proton logout failed; removing local data anyway");
            }
        }
        self.store.delete_account(id)?;
        Ok(())
    }
}
