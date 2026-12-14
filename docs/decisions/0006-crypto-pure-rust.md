# ADR 0006: Proton crypto via proton-crypto-rs with the pure-Rust backend

Status: proposed · 2026-12-14

## Decision
Depend on crates.io `proton-crypto-account = "=0.20.1"` and
`proton-crypto = "=0.14.1"`, both `default-features = false,
features = ["rustpgp"]`. Never set `--cfg forcego`. CI fails if `gopenpgp-sys`,
`bindgen` or `go` appear in `cargo tree`. Use `EncryptionPreferences` from
proton-crypto-account for send preferences.

## Evidence
The pure-Rust build compiled without Go in the environment and passed all 93
upstream tests (research 01 §2). Every operation we need is implemented
(research 01 §3).

## Consequences
- Proton says the crates are "not intended or vetted for general usage
  outside Proton" (README.md:3-4) and doesn't accept contributions. We accept
  this and pin exact versions.
- Upgrades are deliberate: rerun our package round-trip tests on every bump.
- Known advisories in the rpgp tree (RUSTSEC-2023-0071, RSA timing) are
  tracked in `deny.toml` with a written justification.
