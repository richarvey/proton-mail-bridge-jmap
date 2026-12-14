# ADR 0001: Licence AGPL-3.0-or-later, with MIT-sourced ports

Status: accepted · 2026-12-14

## Context
The service handles other people's decrypted mail over a network, so the
AGPL's network clause is the right fit. Sources we draw on:
- proton-crypto-rs: MIT (linked as crates).
- go-proton-api: MIT (© 2020 James Houlahan). REST client and package building
  are ported from it.
- proton-bridge: GPL-3.0. Behaviour reference only.
- WebClients: GPL-3.0. Consulted for API facts only (field names, paths).
  Facts are not copyrightable, and no code is copied.
- Crates: all MIT, Apache-2.0, BSD or ISC (research 04). The transitive
  webpki-roots data licence (CDLA-Permissive-2.0) is avoided by using system
  CA roots.

## Decision
- Licence: `AGPL-3.0-or-later`. SPDX headers on every source file.
- Ported go-proton-api files carry a "Portions derived from go-proton-api,
  MIT, © 2020 James Houlahan" header, and `NOTICE` repeats it with the MIT
  text.
- The plan needs no Bridge code: send preferences come from proton-crypto-account
  (MIT) and package building from go-proton-api (MIT). If a file ever has to
  follow Bridge closely, it keeps Proton's GPL-3.0 copyright notice and is
  listed in `NOTICE` (GPLv3 §13 / AGPLv3 §13 allow the combination).
- `cargo-deny` in CI enforces the licence allow-list and bans `gopenpgp-sys`.
- Slint is excluded: its GPL-3.0-*only* option would pin the project to v3.

## Consequences
The licence position stays simple as long as Bridge stays a behaviour reference.
Reviewers must reject PRs that copy Bridge code without the notice.
