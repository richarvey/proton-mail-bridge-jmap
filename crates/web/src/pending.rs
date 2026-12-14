// SPDX-License-Identifier: AGPL-3.0-or-later
//! Proton logins in progress in the admin UI (between form steps).

use pmbj_engine::login::LoginSession;
use pmbj_proton::HvDetails;
use secrecy::SecretString;

/// What the next form asks for.
pub enum Step {
    Totp,
    MailboxPassword,
    /// Human verification: operator completes it in their own browser.
    HumanVerification(HvDetails),
}

pub struct Pending {
    /// Session id this login belongs to (only that admin may continue it).
    pub owner: String,
    pub created: i64,
    pub step: Step,
    pub session: Option<LoginSession>,
    /// Kept only to retry after human verification; dropped when the login ends.
    pub username: String,
    pub password: SecretString,
    pub token_name: String,
    /// Set once Proton asked for human verification, to allow exactly one retry.
    pub hv_retried: bool,
}
