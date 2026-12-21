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

/// How to type a CLI command (`args`) on this installation, for messages. A
/// Flatpak has no short command on PATH: its app id runs the CLI.
#[must_use]
pub fn cli_command(args: &str) -> String {
    cli_command_for(std::env::var("FLATPAK_ID").ok().as_deref(), args)
}

fn cli_command_for(flatpak_id: Option<&str>, args: &str) -> String {
    match flatpak_id {
        Some(id) if !id.is_empty() => format!("flatpak run {id} {args}"),
        _ => format!("{APP_NAME} {args}"),
    }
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

    #[test]
    fn cli_command_fits_the_installation() {
        assert_eq!(
            cli_command_for(None, "admin-password"),
            "proton-mail-bridge-jmap admin-password"
        );
        assert_eq!(
            cli_command_for(Some("com.example.App"), "admin-password"),
            "flatpak run com.example.App admin-password"
        );
    }
}
