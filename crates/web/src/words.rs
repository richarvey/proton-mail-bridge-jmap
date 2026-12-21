// SPDX-License-Identifier: AGPL-3.0-or-later
//! Plain-language versions of errors for people using the admin UI. The CLI
//! and logs keep the exact wording.

use pmbj_engine::Error as EngineError;
use pmbj_proton::Error as ProtonError;

/// What to tell the user, plus the exact error when it helps a bug report.
#[derive(Debug, PartialEq, Eq)]
pub struct Friendly {
    pub message: &'static str,
    pub detail: Option<String>,
}

/// Explains why adding an account did not work.
#[must_use]
pub fn sign_in_error(e: &EngineError) -> Friendly {
    let plain = |message| Friendly {
        message,
        detail: None,
    };
    let detailed = |message| Friendly {
        message,
        detail: Some(e.to_string()),
    };
    match e {
        EngineError::Proton(p) => match p {
            ProtonError::WrongPassword => plain(
                "Those details didn’t match a Proton account. Check for typos and give it another go.",
            ),
            ProtonError::HumanVerification(_) => plain(
                "Proton is still asking for its verification step. This sometimes clears by itself, so please try again in a little while.",
            ),
            ProtonError::Fido2Unsupported => plain(
                "This account only uses a security key for two-factor sign-in, and the bridge can’t work with those yet. If you also turn on an authenticator app in your Proton settings, you’ll be able to sign in here.",
            ),
            ProtonError::SessionExpired | ProtonError::NotLoggedIn => {
                plain("Proton ended this sign-in before it finished. Please start again.")
            }
            ProtonError::AppVersionRejected(_) => detailed(
                "Proton didn’t accept this version of the bridge, so we stopped there. Your username and password aren’t the cause. A newer version of the bridge may help.",
            ),
            ProtonError::ServerProofMismatch => detailed(
                "We couldn’t confirm that we were really talking to Proton, so we stopped to keep your account safe. Check your network connection before you try again.",
            ),
            ProtonError::Crypto(_) => detailed(
                "We couldn’t unlock your mailbox. If your account has a separate mailbox password, check that one and try again.",
            ),
            ProtonError::Network(_) => {
                detailed("We couldn’t reach Proton. Check your internet connection and try again.")
            }
            _ if p.is_transient() => {
                detailed("Proton is busy at the moment. Please try again in a few minutes.")
            }
            _ => detailed("Something went wrong while signing in to Proton."),
        },
        _ => detailed("Something went wrong while adding this account."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_problems_are_plain_and_unknown_ones_keep_the_detail() {
        let wrong = sign_in_error(&EngineError::Proton(ProtonError::WrongPassword));
        assert!(wrong.message.contains("didn’t match") && wrong.detail.is_none());

        let api = |status| {
            sign_in_error(&EngineError::Proton(ProtonError::Api {
                status,
                code: 2000,
                message: "odd".into(),
            }))
        };
        assert!(api(503).message.contains("busy"));
        let odd = api(400);
        assert!(odd.message.contains("went wrong"));
        assert!(odd.detail.is_some_and(|d| d.contains("2000")));
    }
}
