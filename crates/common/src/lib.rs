// SPDX-License-Identifier: AGPL-3.0-or-later
//! Project-wide constants. The project name lives here (and in the bin
//! crate's `[[bin]] name`); renaming the project means editing those two.

/// Human-readable project name. Also used in the Proton app-version header.
pub const APP_NAME: &str = "proton-mail-bridge-jmap";

/// Crate version, shared by the whole workspace.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Statement shown wherever the project identifies itself.
pub const UNOFFICIAL_NOTICE: &str = "Unofficial. Not affiliated with or endorsed by Proton AG.";

/// Operating-system label in the form Proton clients use (`linux`, `macos`, `windows`).
#[must_use]
pub fn api_os() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    }
}

/// Default `x-pm-appversion`: `<os>-proton-mail-bridge-jmap@<version>`.
/// It names this project; it never impersonates an official Proton app.
#[must_use]
pub fn default_app_version() -> String {
    format!("{}-{}@{}", api_os(), APP_NAME, APP_VERSION)
}

/// User-Agent for requests to Proton.
#[must_use]
pub fn user_agent() -> String {
    format!(
        "{APP_NAME}/{APP_VERSION} (unofficial; +https://code.squarecows.com/ric_harvey/proton-mail-bridge-jmap)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_names_this_project() {
        let v = default_app_version();
        assert!(v.contains("-proton-mail-bridge-jmap@"));
        assert!(!v.contains("bridge@") || v.contains("jmap@"));
    }
}
