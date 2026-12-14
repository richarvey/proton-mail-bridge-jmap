// SPDX-License-Identifier: AGPL-3.0-or-later
// Portions derived from go-proton-api (MIT, © 2020 James Houlahan): manager_auth.go, auth.go.
//! SRP login, TOTP second factor and logout.

use proton_crypto::srp::SRPProvider;
use reqwest::Method;
use secrecy::{ExposeSecret, SecretString};
use serde_json::json;

use crate::error::{Error, HvDetails, Result};
use crate::http::{ProtonHttp, Session};
use crate::types::{Auth, AuthInfo};

/// 2FA bitmask values (go-proton-api `manager_auth_types.go:76-88`).
const HAS_TOTP: i64 = 1;
const HAS_FIDO2: i64 = 2;

/// Password mode: 2 means a separate mailbox password unlocks the keys.
pub const TWO_PASSWORD_MODE: i64 = 2;

/// Result of the first login step.
#[derive(Debug)]
pub struct LoginOutcome {
    pub user_id: String,
    /// A TOTP code must be submitted with [`submit_totp`] before anything else.
    pub needs_totp: bool,
    /// The account uses a separate mailbox password for its keys.
    pub two_password_mode: bool,
}

/// The empty FIDO2 object go-proton-api always sends (`Auth2FAReq` embeds it).
fn empty_fido2() -> serde_json::Value {
    json!({
        "AuthenticationOptions": null,
        "ClientData": "",
        "AuthenticatorData": "",
        "Signature": "",
        "CredentialID": null
    })
}

/// Performs SRP login. On success the session is stored in `http`.
///
/// `hv` is set only after the operator has completed human verification in
/// their own browser; it adds the verification headers to `POST /auth/v4`.
pub async fn login(
    http: &ProtonHttp,
    username: &str,
    password: &SecretString,
    hv: Option<&HvDetails>,
) -> Result<LoginOutcome> {
    http.set_session(None).await;
    let info: AuthInfo = http
        .call(Method::POST, "/auth/v4/info", |r| {
            r.json(&json!({ "Username": username }))
        })
        .await?;

    let srp = proton_crypto::new_srp_provider();
    let proof = srp
        .generate_client_proof(
            username,
            password.expose_secret(),
            info.version,
            &info.salt,
            &info.modulus,
            &info.server_ephemeral,
        )
        .map_err(|e| Error::Crypto(format!("SRP: {e}")))?;

    let body = json!({
        "FIDO2": empty_fido2(),
        "Username": username,
        "ClientEphemeral": proof.ephemeral,
        "ClientProof": proof.proof,
        "SRPSession": info.srp_session,
    });
    let auth: Auth = http
        .call(Method::POST, "/auth/v4", |r| {
            let r = r.json(&body);
            match hv {
                Some(h) => r
                    .header("x-pm-human-verification-token", &h.human_verification_token)
                    .header("x-pm-human-verification-token-type", h.token_type()),
                None => r,
            }
        })
        .await?;

    if !proof.compare_server_proof(&auth.server_proof) {
        return Err(Error::ServerProofMismatch);
    }

    let enabled = auth.two_fa.enabled;
    let needs_totp = enabled & HAS_TOTP != 0;
    if enabled & HAS_FIDO2 != 0 && !needs_totp {
        return Err(Error::Fido2Unsupported);
    }
    http.set_session(Some(Session {
        uid: auth.uid.clone(),
        access_token: SecretString::from(auth.access_token.clone()),
        refresh_token: SecretString::from(auth.refresh_token.clone()),
    }))
    .await;

    Ok(LoginOutcome {
        user_id: auth.user_id,
        needs_totp,
        two_password_mode: auth.password_mode == TWO_PASSWORD_MODE,
    })
}

/// Submits a TOTP code (`POST /auth/v4/2fa`).
pub async fn submit_totp(http: &ProtonHttp, code: &str) -> Result<()> {
    let body = json!({ "TwoFactorCode": code.trim(), "FIDO2": empty_fido2() });
    let _: serde_json::Value = http
        .call(Method::POST, "/auth/v4/2fa", |r| r.json(&body))
        .await?;
    Ok(())
}

/// Ends the Proton session (`DELETE /auth/v4`).
pub async fn logout(http: &ProtonHttp) -> Result<()> {
    let res: Result<serde_json::Value> = http.call(Method::DELETE, "/auth/v4", |r| r).await;
    http.set_session(None).await;
    res.map(|_| ())
}
