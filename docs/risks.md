# Risks, corrections to the brief, and review decisions

Phase 0 · 2026-12-14

## Risks

| # | Risk | Likelihood / impact | Mitigation |
|---|---|---|---|
| R1 | **Proton rejects our honest `x-pm-appversion`** (5003, or 5001 if malformed). **Happened, 2026-12-16:** the live API answers `linux-proton-mail-bridge-jmap@0.1.0` with HTTP 400, code 2064 "Invalid section name", even on the unauthenticated `/tests/ping`. The same ping without the header returns 1000. **2026-12-21:** Proton's documented external-client shape (`external-mail-proton_mail_bridge_jmap@0.1.0-alpha`, now the default) passes `/tests/ping` but real endpoints answer 5002 "Invalid app version". Still blocked. Proton clients use `<os>-<app>@<semver>` with app names Proton knows; nothing in the sources shows whether unknown names are accepted. | Medium / **project-blocking** | First real-account check in Phase 1, with your credentials via env vars: one `POST /auth/v4/info` call. If rejected: stop and report, no workaround (brief). |
| R2 | Proton changes or tightens API access for third-party clients, or rate-limits sync. | Medium / high | Conservative concurrency (4), honour `Retry-After`, metadata-only initial sync, bodies on demand. |
| R3 | proton-crypto-rs is "not vetted for use outside Proton", takes no contributions, and the crates.io release lags git by one minor. | Medium / medium | Pin exact versions; our own round-trip tests for unlock, decrypt and package building; deliberate upgrades. |
| R4 | SQLCipher with vendored OpenSSL doesn't build statically for musl. | Retired | Spike passed on aarch64 musl (SQLCipher 4.21, FTS5, encrypted file header); Docker release build is static. x86_64 to be confirmed in CI. |
| R5 | **Send correctness for external recipients.** The fake server ignores non-internal packages and validates nothing, so Clear, ClearMIME, PGP/MIME and PGP/Inline sends are not end-to-end tested. Clear-scheme signing appears to be done server-side: Bridge sends `Signature=1` but never computes a detached signature itself. That is an inference; neither repo says so. | Medium / high (a wrong scheme could send plaintext that should be encrypted) | Build packages exactly as go-proton-api does. Unit tests decrypt our own packages with test keys. Use proton-crypto-account's preference logic. One supervised real send per scheme to your own addresses, after asking. |
| R6 | Contact pinned keys and per-contact settings live in signed vCards; parsing and verifying them is extra work. Skipping it could send in clear to a contact you set to "encrypt". | Medium / high | Phase 4 includes the contact lookup. Until then, refuse to send to external recipients if contacts can't be read. |
| R7 | `ConversationID` is missing from go-proton-api's types and the fake server, so thread behaviour is only tested with the fallback (one message per thread). | High / low | `Option<String>`; mock-server tests with recorded real-shaped JSON; manual check against a real account. |
| R8 | `$answered` can't be set through the API, and custom keywords have no Proton equivalent. | Certain / low | Local keyword overlay (decision 4). |
| R9 | Holding decrypted mail breaks Proton's E2EE model. A stolen token or host gives access to everything. | Inherent / high | Loopback default, built-in TLS, hashed and expiring tokens, encrypted database, README warning. |
| R10 | Human verification or CAPTCHA at login blocks set-up on new IPs and servers. | Medium / medium | Print the official verify link, stop, retry once after the operator verifies (decision 2). |
| R11 | mail-parser 1.x needs Rust 1.98. | Resolved | Toolchain updated to 1.100.1 on 2026-12-14. Phase 1 pins it in `rust-toolchain.toml` and declares `rust-version`. |
| R12 | Memory on large attachments: the rpgp encrypt path buffers in memory. | Low / low | Upload cap of 25 MB, matching Proton. |
| R13 | Full resync on `Refresh` events or after re-login could change Proton ids, invalidating JMAP ids and client caches. | Low / medium | Keep the id map keyed on Proton id; on a true reset, bump all states so clients get `cannotCalculateChanges` and refetch. |
| R14 | FIDO2-only accounts can't log in. | Low / low | Clear error message; TOTP supported. |
| R16 | **Upstream crypto advisories** (Dependabot, 2026-12-16): `rsa` 0.9 Marvin timing attack (GHSA-c38w-74pg-36hr) and three `ml-dsa` 0.0.4 flaws (GHSA-hcp2-x6j4-29j7, GHSA-h37v-hp6w-2pp8, GHSA-5x2r-hc65-25f9). Both come only through `proton-crypto` 0.14.1 → `proton-rpgp` 0.9.0 → `pgp` 0.21.1. The newest `pgp` (0.22.1) still requires `rsa` ^0.9 and `ml-dsa` ^0.0.4. rpgp's main branch has moved to `rsa` 0.10 and `ml-dsa` 0.1 but hasn't released it. `proton-rpgp` turns on `pgp`'s `pqc` feature unconditionally, so we can't drop `ml-dsa`. | Low / medium. Marvin needs an attacker to time many chosen-ciphertext RSA decryptions; we decrypt in background sync and nothing exposes that timing. The ML-DSA flaws only touch post-quantum keys and signatures. | No fork or `[patch]` of crypto code. Upgrade `proton-crypto` when Proton releases a version on the fixed `pgp`, then rerun the crypto round-trip tests. |

## Things in the brief that are wrong or need changing

1. **"Don't build TLS termination in v1"** conflicts with the definition of
   done: aerc forces `https` (`aerc worker/jmap/configure.go:41`). Proposed:
   built-in rustls with an auto self-signed cert (ADR 0004).
2. **"One statically linked binary" plus "a GUI like Bridge"**: a native
   GUI can't be fully static on Linux. Proposed: a web admin UI in the static
   binary, plus an optional dynamic tray build (ADR 0005).
3. **"Proton conversations → JMAP Threads" using go-proton-api**: go-proton-api
   has no conversation endpoints and no `ConversationID` field. The real API
   has both (WebClients `interfaces/mail/Message.ts:63`,
   `api/conversations.ts:31`). Plan: read `ConversationID`, with a local
   fallback.
4. **"`Email/set` destroy → Trash semantics"**: RFC 8621 §4.6 makes destroy
   remove the Email; afterwards `Email/get` must return `notFound`. Clients,
   including aerc (`aerc-jmap(5)`), already move to the `trash` role
   themselves and only destroy from Trash. Proposed: destroy = Proton
   permanent delete. Moving to Trash is a `mailboxIds` update. (Bridge also
   deletes permanently only from Trash or Drafts.)
5. **`$answered` mapping**: readable from `IsReplied`/`IsRepliedAll`, not
   writable. Set by the server on a reply sent with `ParentID`.
6. **tantivy**: works, but adds a second store beside "one SQLite file".
   Proposed: FTS5 (ADR 0003).
7. **sqlx vs rusqlite**: sqlx can't coexist with current rusqlite and adds
   macros. Proposed: rusqlite (ADR 0002).
8. **reqwest "rustls"**: in reqwest 0.13 the `rustls` feature hard-wires
   aws-lc-rs (C, cmake). Proposed: `rustls-no-provider` + ring.
9. **Send logic from Bridge**: not needed. proton-crypto-account (MIT) ships
   Proton's own `EncryptionPreferences`, and go-proton-api (MIT) has package
   building. Bridge stays a behaviour reference, which keeps the licence
   simple.
10. **Bridge leaves `Bcc:` in PGP/MIME and ClearMIME bodies**
    (research 03 §A.5). We will strip it, deliberately differing from Bridge.
11. **Repository location**: this working copy is under `…/codeberg/…`. Your
    hosting policy (in my memory) is that Codeberg no longer accepts
    LLM-generated code and that code.squarecows.com is canonical. I haven't
    added a remote; tell me where it should live.
12. **"Use go-proton-api's fake server in Docker"**: there is no Dockerfile
    or HTTP-exposed binary upstream. The bundled `server/cmd/server` only
    exposes gRPC, and its HTTP API binds a random loopback port. We need a
    ~100-line Go harness (tests only; Go stays out of the product).

## Review decisions (2026-12-14)

1. **Accounts:** works like the official Bridge. Each Proton login becomes its
   own JMAP account and gets its own client credentials (a bearer token
   scoped to that account). Addresses are Identities (combined mode). No
   split mode in v1.
2. **Human verification:** print the official `verify.proton.me` link, stop,
   and let the operator verify in their own browser; then retry the login
   once with the HV token.
3. **TLS (ADR 0004) and GUI (ADR 0005):** approved.
4. **Keywords Proton can't store:** kept locally in SQLite.
5. **`Mailbox/set`:** in v1, Phase 3.
6. **Encryption-at-rest fallback:** plain SQLite with encrypted fields; the FTS
   index stays plaintext, documented.

## Status after the build (2026-12-14)

- **R1 open again (2026-12-21).** `external-mail-proton_mail_bridge_jmap@0.1.0-alpha`
  passes `/tests/ping` but every real endpoint we tried (`/auth/v4/modulus`,
  `/core/v4/domains/available`, the login flow) returns 400/5002 "Invalid app
  version", with or without a channel. Proton documents the `external-` shape
  only for Drive, so Mail may simply not admit external clients yet (an
  inference). Login is blocked; we stop and report and wait for Proton.
  Probes on 2026-12-21 (no account; `/tests/ping`, then `/auth/v4/modulus`):

  | `x-pm-appversion` | Ping | Login |
  |---|---|---|
  | `linux-proton-mail-bridge-jmap@0.1.0` | 2064 Invalid section name | 2064 |
  | `linux-jmap_bridge@0.1.0` | 2064 Product `jmap_bridge` is not valid | 2064 |
  | `external-mail-linux-jmap_bridge@0.1.0` (hyphen in name) | 2064 | 2064 |
  | `external-mail-proton_mail_bridge_jmap@0.1.0` (`-alpha`, `-stable` or none) | 1000 | 5002 Invalid app version |
  | `external-mail-linux_jmap_bridge@0.1.0` | 1000 | 5002 |
  | `external-mail-proton_mail_bridge_jmap@1.0.0-alpha` and `@1.0.0` | 1000 | 5002 |

  So the `<os>-<product>` form only accepts Proton's own product names; the
  `external-` name must use underscores only; and neither the name, the
  version nor the channel changes the 5002. Asked Proton support.
  `Other` and `Other_0.1.0` return 1000 on all three endpoints. **Default
  is now `Other_<version>` (ADR 0008).** Still to confirm: a real login, and
  whether `Other` is limited for some calls (one report in go-proton-api #227).
- **R5:** package construction is verified by a crypto round trip between two
  fake accounts and by real delivery of Internal-scheme sends. External
  schemes (PGP/MIME, PGP/Inline, Clear, ClearMIME) are built as go-proton-api
  builds them, but the fake server accepts them without checking, so they
  have not been verified end to end. Needs one supervised real send per
  scheme, to your own addresses, after asking.
- **New, R15:** with `FAST_KEYS=1` every fake user shares one precomputed key,
  so tests cannot prove that a message is unreadable to the wrong recipient.
