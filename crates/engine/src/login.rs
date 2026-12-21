// SPDX-License-Identifier: AGPL-3.0-or-later
//! Interactive login shared by the CLI and the admin UI.
//!
//! Like Proton Bridge, a successful login issues credentials for the mail
//! client: here a bearer token scoped to the new account, shown once.

use std::sync::Arc;

use pmbj_proton::{HvDetails, ProtonHttp, api, auth, crypto};
use pmbj_store::accounts::{Account as StoredAccount, AccountSecrets};
use secrecy::{ExposeSecret, SecretString};

use crate::{Engine, Error, Result};

/// What the caller must supply next.
#[derive(Debug)]
pub enum LoginStep {
    /// Ask for a 6-digit TOTP code and call [`LoginSession::totp`].
    NeedTotp,
    /// Two-password account: ask for the mailbox password and call
    /// [`LoginSession::mailbox_password`].
    NeedMailboxPassword,
    /// Finished. `token` is the new client credential; it cannot be shown again.
    Done {
        account: Box<StoredAccount>,
        token: String,
    },
}

/// An in-progress login.
pub struct LoginSession {
    engine: Arc<Engine>,
    http: ProtonHttp,
    password: SecretString,
    needs_totp: bool,
    two_password: bool,
    token_name: String,
}

impl std::fmt::Debug for LoginSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginSession").finish_non_exhaustive()
    }
}

impl LoginSession {
    /// Starts SRP login. `hv` is passed only after the operator completed human
    /// verification in their own browser (see [`pmbj_proton::Error::HumanVerification`]).
    pub async fn start(
        engine: Arc<Engine>,
        username: &str,
        password: SecretString,
        hv: Option<&HvDetails>,
        token_name: &str,
    ) -> Result<(Self, LoginStep)> {
        let http = ProtonHttp::new(engine.config().proton.clone())?;
        let out = auth::login(&http, username, &password, hv).await?;
        let mut s = Self {
            engine,
            http,
            password,
            needs_totp: out.needs_totp,
            two_password: out.two_password_mode,
            token_name: token_name.to_owned(),
        };
        let step = s.next(None).await?;
        Ok((s, step))
    }

    pub async fn totp(&mut self, code: &str) -> Result<LoginStep> {
        if !self.needs_totp {
            return Err(Error::Invalid("no TOTP code was requested".into()));
        }
        auth::submit_totp(&self.http, code).await?;
        self.needs_totp = false;
        self.next(None).await
    }

    pub async fn mailbox_password(&mut self, password: SecretString) -> Result<LoginStep> {
        self.next(Some(password)).await
    }

    async fn next(&mut self, mailbox_password: Option<SecretString>) -> Result<LoginStep> {
        if self.needs_totp {
            return Ok(LoginStep::NeedTotp);
        }
        let mailbox = match (self.two_password, mailbox_password) {
            (true, None) => return Ok(LoginStep::NeedMailboxPassword),
            (true, Some(p)) => p,
            (false, _) => self.password.clone(),
        };
        self.finish(&mailbox).await
    }

    async fn finish(&mut self, mailbox_password: &SecretString) -> Result<LoginStep> {
        let user = api::get_user(&self.http).await?;
        let addresses = api::get_addresses(&self.http).await?;
        let salts = api::get_salts(&self.http).await?;
        let key_pass = crypto::derive_key_passphrase(mailbox_password, &salts, &user)?;
        // Prove the passphrase works before storing anything.
        crypto::unlock(&user, &addresses, &key_pass)?;

        let email = addresses
            .iter()
            .find(|a| a.is_enabled())
            .map(|a| a.email.clone())
            .unwrap_or_else(|| user.email.clone());
        let store = self.engine.store();
        let account = store.upsert_account(&email, &user.id, &user.display_name)?;
        let session = self
            .http
            .session()
            .await
            .ok_or(pmbj_proton::Error::NotLoggedIn)?;
        store.save_secrets(
            &account.id,
            &AccountSecrets {
                uid: session.uid.clone(),
                access_token: session.access_token.expose_secret().to_owned(),
                refresh_token: session.refresh_token.expose_secret().to_owned(),
                key_pass: key_pass.expose_secret().clone(),
            },
        )?;
        store.sync_identities(
            &account.id,
            &crate::account::identities_from(&addresses, &user),
        )?;
        // Signing in again: drop the connection using the old session, so the
        // next reconcile connects with the new one.
        self.engine.disconnect(&account.id).await;
        let (_, token) = store.create_token(&account.id, &self.token_name, None)?;
        tracing::info!(account = %account.id, "logged in to Proton");
        Ok(LoginStep::Done {
            account: Box::new(account),
            token,
        })
    }
}
