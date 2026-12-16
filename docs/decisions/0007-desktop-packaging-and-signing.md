# ADR 0007: Desktop packaging and code signing

Status: proposed · 2026-12-16

## Context
The desktop app (ADR 0005) is to be installable the way people expect on
each platform: a notarised macOS app (also through the Homebrew tap), a
signed Windows download, and a Flatpak. On every platform the CLI must work
from a shell against the same data the tray app uses.

## Decision
- **One package per platform holds both binaries.** The macOS app carries the
  CLI at `Contents/MacOS/proton-mail-bridge-jmap` (the cask links it onto
  PATH). The Windows zip holds both exes. The Flatpak's command runs the tray
  app with no arguments and the CLI with any
  (`flatpak run com.squarecows.ProtonMailBridgeJMAP token list`).
- **The CLI reads the desktop app's keychain key** (new `pmbj-keychain` crate,
  read-only `stored_key()`), behind a `keychain` cargo feature that the
  desktop packages enable and the static Docker build leaves off.
- **macOS:** universal (arm64 + x86_64) build, Developer ID signed with the
  hardened runtime and no entitlements (not sandboxed; `keyring` uses the
  login keychain, which needs none). The app is notarised and stapled, then
  the DMG too, so both pass Gatekeeper offline. App Store Connect API key for
  notarytool. Bundle ID `com.squarecows.proton-mail-bridge-jmap`.
- **Windows:** free signing through SignPath Foundation (OSS programme), via
  `signpath/github-action-submit-signing-request` on GitHub-hosted runners.
  Each exe embeds a version resource (`winresource`, build.rs) so the
  artifact configuration can enforce product name and version, as the
  Foundation requires. The certificate's publisher is "SignPath Foundation".
- **Flatpak:** Freedesktop 26.08 runtime; no display socket (the tray is
  StatusNotifierItem over D-Bus and URLs open through the portal). Network
  shared, which is also what exposes the JMAP port: Flatpak has no per-port
  permission, and with the network shared the sandbox's 127.0.0.1 is the
  host's. The build installs the toolchain `rust-toolchain.toml` pins with a
  checksum-pinned rustup, because Flathub's Rust extension (1.98) is older
  than the workspace's `rust-version` (1.100). The build has network access,
  so it is a bundle attached to releases, not a Flathub submission.
- Releases are built by `.github/workflows/release.yml`; a `v*` tag makes a
  draft GitHub release to check and publish by hand.

## Consequences
Signing and notarisation turn on when their secrets exist; until then the
workflow still builds everything, ad-hoc signed or unsigned, with a warning.
SignPath needs the project accepted first (an OSI licence, a public
repository, an existing release, a code-signing policy on the home page, MFA
for the team) and a person approves each signing request. The macOS keychain
item is created by the tray app, so the first time the CLI reads it macOS asks
once ("Always Allow"). A Flathub listing would need vendored crates
(flatpak-cargo-generator) and an offline build.
