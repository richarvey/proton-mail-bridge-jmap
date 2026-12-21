// SPDX-License-Identifier: AGPL-3.0-or-later
//! Project-wide constants. The project name lives here (and in the bin
//! crate's `[[bin]] name`); renaming the project means editing those two.

/// Human-readable project name. Also used in the Proton app-version header.
pub const APP_NAME: &str = "proton-mail-bridge-jmap";

/// Crate version, shared by the whole workspace.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Statement shown wherever the project identifies itself.
pub const UNOFFICIAL_NOTICE: &str = "Unofficial. Not affiliated with or endorsed by Proton AG.";

/// Public home of the project, given to Proton in the User-Agent.
pub const PROJECT_URL: &str = "https://github.com/richarvey/proton-mail-bridge-jmap";

/// Default `x-pm-appversion`: `Other_<version>` (ADR 0008).
///
/// `Other_<SemVer>` is the slot Proton's Mail API accepts for clients that
/// aren't Proton's own (go-proton-api issue #227). It claims to be no Proton
/// app. The project itself is named in [`user_agent`]. Named forms were
/// refused: `<os>-<name>@…` with 2064 and `external-mail-…` with 5002
/// (docs/risks.md R1).
#[must_use]
pub fn default_app_version() -> String {
    format!("Other_{APP_VERSION}")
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
    fn app_version_is_the_generic_third_party_slot() {
        assert_eq!(default_app_version(), format!("Other_{APP_VERSION}"));
        let lower = default_app_version().to_lowercase();
        for official in ["bridge", "web-mail", "drive", "ios", "android"] {
            assert!(!lower.contains(official), "must not name {official}");
        }
    }

    #[test]
    fn user_agent_names_this_project() {
        let ua = user_agent();
        assert!(ua.starts_with("proton-mail-bridge-jmap/"));
        assert!(ua.contains("unofficial"));
        assert!(ua.contains(PROJECT_URL));
    }
}
