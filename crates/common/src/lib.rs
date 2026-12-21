// SPDX-License-Identifier: AGPL-3.0-or-later
//! Project-wide constants. The project name lives here (and in the bin
//! crate's `[[bin]] name`); renaming the project means editing those two.

/// Human-readable project name. Also used in the Proton app-version header.
pub const APP_NAME: &str = "proton-mail-bridge-jmap";

/// Crate version, shared by the whole workspace.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Statement shown wherever the project identifies itself.
pub const UNOFFICIAL_NOTICE: &str = "Unofficial. Not affiliated with or endorsed by Proton AG.";

/// Project identifier in the app-version header: lowercase letters and
/// underscores, as Proton's external-client rules require.
pub const APP_ID: &str = "proton_mail_bridge_jmap";

/// Release channel in the app-version header: `stable`, `beta` or `alpha`.
pub const APP_CHANNEL: &str = "alpha";

/// Public home of the project, given to Proton in the User-Agent.
pub const PROJECT_URL: &str = "https://github.com/richarvey/proton-mail-bridge-jmap";

/// Default `x-pm-appversion`: `external-mail-proton_mail_bridge_jmap@<version>-<channel>`.
///
/// Follows Proton's rule for third-party clients,
/// `external-<product>-<name>@<semver>-<channel>` (Proton Drive SDK README,
/// "Operational requirements"). It names this project and never
/// impersonates an official Proton app. On 2026-12-21 the live API passed it
/// on `/tests/ping` but answered 5002 elsewhere; see docs/risks.md R1.
#[must_use]
pub fn default_app_version() -> String {
    format!("external-mail-{APP_ID}@{APP_VERSION}-{APP_CHANNEL}")
}

/// User-Agent for requests to Proton.
#[must_use]
pub fn user_agent() -> String {
    format!("{APP_NAME}/{APP_VERSION} (unofficial; +{PROJECT_URL})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_follows_external_client_shape() {
        let v = default_app_version();
        assert_eq!(
            v,
            format!("external-mail-proton_mail_bridge_jmap@{APP_VERSION}-alpha")
        );
        let (name, rest) = v.split_once('@').expect("has @");
        assert!(name.starts_with("external-mail-"));
        let id = &name["external-mail-".len()..];
        assert!(id.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
        assert_eq!(id, APP_NAME.replace('-', "_"));
        assert!(["stable", "beta", "alpha"].contains(&rest.rsplit('-').next().unwrap_or("")));
    }
}
