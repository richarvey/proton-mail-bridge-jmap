// SPDX-License-Identifier: AGPL-3.0-or-later
//! A connected Proton account: HTTP session, unlocked keys and background tasks.

use std::sync::Arc;

use pmbj_proton::crypto::MailCrypto;
use pmbj_proton::types::{Address, User};
use pmbj_proton::{ProtonHttp, Session, api};
use pmbj_store::accounts::AccountSecrets;
use pmbj_store::identities::IdentityUpsert;
use secrecy::{ExposeSecret, SecretBox, SecretString};
use tokio::sync::{Mutex, RwLock};
use tokio::task::AbortHandle;

use crate::{Engine, Error, Result};

pub struct Account {
    pub id: String,
    pub http: ProtonHttp,
    crypto: RwLock<Arc<dyn MailCrypto>>,
    addresses: RwLock<Vec<Address>>,
    /// Serialises sync and event application for this account.
    pub(crate) apply_lock: Mutex<()>,
    tasks: std::sync::Mutex<Vec<AbortHandle>>,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Builds an HTTP client restored from sealed secrets, persisting refreshed tokens.
pub(crate) async fn restore_http(
    engine: &Engine,
    id: &str,
) -> Result<(ProtonHttp, AccountSecrets)> {
    let secrets = engine
        .store()
        .load_secrets(id)?
        .ok_or_else(|| Error::NotConnected("no stored Proton session; log in again".into()))?;
    let http = ProtonHttp::new(engine.config().proton.clone())?;
    http.set_session(Some(Session {
        uid: secrets.uid.clone(),
        access_token: SecretString::from(secrets.access_token.clone()),
        refresh_token: SecretString::from(secrets.refresh_token.clone()),
    }))
    .await;
    let store = engine.store().clone();
    let account_id = id.to_owned();
    let key_pass = secrets.key_pass.clone();
    http.set_refresh_hook(Arc::new(move |s: &Session| {
        let updated = AccountSecrets {
            uid: s.uid.clone(),
            access_token: s.access_token.expose_secret().to_owned(),
            refresh_token: s.refresh_token.expose_secret().to_owned(),
            key_pass: key_pass.clone(),
        };
        if let Err(e) = store.save_secrets(&account_id, &updated) {
            tracing::error!(error = %e, "could not persist refreshed Proton tokens");
        }
    }))
    .await;
    Ok((http, secrets))
}

/// Identity rows for the account's sendable addresses.
pub(crate) fn identities_from(addresses: &[Address], user: &User) -> Vec<IdentityUpsert> {
    addresses
        .iter()
        .filter(|a| a.is_enabled())
        .map(|a| IdentityUpsert {
            proton_id: a.id.clone(),
            email: a.email.clone(),
            name: if a.display_name.is_empty() {
                user.display_name.clone()
            } else {
                a.display_name.clone()
            },
            may_send: a.send,
            sort_order: a.order,
        })
        .collect()
}

impl Account {
    /// Restores the session, unlocks keys and refreshes identities.
    pub async fn connect(engine: &Engine, id: &str) -> Result<Arc<Self>> {
        let (http, secrets) = restore_http(engine, id).await?;
        let user = api::get_user(&http).await?;
        let addresses = api::get_addresses(&http).await?;
        let key_pass = SecretBox::new(Box::new(secrets.key_pass.clone()));
        let crypto = pmbj_proton::crypto::unlock(&user, &addresses, &key_pass)?;
        engine
            .store()
            .sync_identities(id, &identities_from(&addresses, &user))?;
        engine.store().set_account_status(id, "active", "")?;
        tracing::info!(account = %id, "account connected");
        Ok(Arc::new(Self {
            id: id.to_owned(),
            http,
            crypto: RwLock::new(crypto),
            addresses: RwLock::new(addresses),
            apply_lock: Mutex::new(()),
            tasks: std::sync::Mutex::new(Vec::new()),
        }))
    }

    pub async fn crypto(&self) -> Arc<dyn MailCrypto> {
        self.crypto.read().await.clone()
    }

    pub async fn addresses(&self) -> Vec<Address> {
        self.addresses.read().await.clone()
    }

    /// Re-reads user and addresses and re-unlocks keys (after address/user events).
    pub(crate) async fn reload_keys(&self, engine: &Engine) -> Result<()> {
        let secrets = engine
            .store()
            .load_secrets(&self.id)?
            .ok_or_else(|| Error::NotConnected(self.id.clone()))?;
        let user = api::get_user(&self.http).await?;
        let addresses = api::get_addresses(&self.http).await?;
        let key_pass = SecretBox::new(Box::new(secrets.key_pass.clone()));
        let crypto = pmbj_proton::crypto::unlock(&user, &addresses, &key_pass)?;
        engine
            .store()
            .sync_identities(&self.id, &identities_from(&addresses, &user))?;
        *self.crypto.write().await = crypto;
        *self.addresses.write().await = addresses;
        Ok(())
    }

    /// Starts the sync + event loop (and background indexing) tasks.
    pub fn start(self: &Arc<Self>, engine: Arc<Engine>) {
        let me = self.clone();
        let eng = engine.clone();
        let main = tokio::spawn(async move { crate::events::run(eng, me).await });
        let mut tasks = match self.tasks.lock() {
            Ok(t) => t,
            Err(p) => p.into_inner(),
        };
        tasks.push(main.abort_handle());
        if engine.config().index_bodies {
            let me = self.clone();
            let idx = tokio::spawn(async move { crate::body::index_loop(engine, me).await });
            tasks.push(idx.abort_handle());
        }
    }

    pub fn stop(&self) {
        let tasks = match self.tasks.lock() {
            Ok(t) => t,
            Err(p) => p.into_inner(),
        };
        for t in tasks.iter() {
            t.abort();
        }
    }
}
