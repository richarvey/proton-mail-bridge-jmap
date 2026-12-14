# Risks, corrections to the brief, and open questions

Phase 0 · 2026-12-14

## Risks

| # | Risk | Likelihood / impact | Mitigation |
|---|---|---|---|
| R1 | **Proton rejects our honest `x-pm-appversion`** (5003, or 5001 if malformed). Proton clients use `<os>-<app>@<semver>` with app names Proton knows; nothing in the sources shows whether unknown names are accepted. | Medium / **project-blocking** | First real-account check in Phase 1, with your credentials via env vars: one `POST /auth/v4/info` call. If rejected: stop and report, no workaround (brief). |
| R2 | Proton changes or tightens API access for third-party clients, or rate-limits sync. | Medium / high | Conservative concurrency (4), honour `Retry-After`, metadata-only initial sync, bodies on demand. |
| R3 | proton-crypto-rs is "not vetted for use outside Proton", takes no contributions, and the crates.io release lags git by one minor. | Medium / medium | Pin exact versions; our own round-trip tests for unlock, decrypt and package building; deliberate upgrades. |
| R4 | SQLCipher with vendored OpenSSL doesn't build statically for musl on one of x86_64/aarch64. | Low–medium / medium | Phase 1 spike before anything depends on it. Fallback in ADR 0002, with your approval. |
| R5 | **Send correctness for external recipients.** The fake server ignores non-internal packages and validates nothing, so Clear, ClearMIME, PGP/MIME and PGP/Inline sends are not end-to-end tested. Clear-scheme signing appears to be done server-side: Bridge sends `Signature=1` but never computes a detached signature itself. That is an inference; neither repo says so. | Medium / high (a wrong scheme could send plaintext that should be encrypted) | Build packages exactly as go-proton-api does. Unit tests decrypt our own packages with test keys. Use proton-crypto-account's preference logic. One supervised real send per scheme to your own addresses, after asking. |
| R6 | Contact pinned keys and per-contact settings live in signed vCards; parsing and verifying them is extra work. Skipping it could send in clear to a contact you set to "encrypt". | Medium / high | Phase 4 includes the contact lookup. Until then, refuse to send to external recipients if contacts can't be read. |
| R7 | `ConversationID` is missing from go-proton-api's types and the fake server, so thread behaviour is only tested with the fallback. | High / low | `Option<String>`; mock-server tests with recorded real-shaped JSON; manual check against a real account. |
| R8 | `$answered` can't be set through the API, and custom keywords have no Proton equivalent. | Certain / low | Local keyword overlay (open question 4). |
| R9 | Holding decrypted mail breaks Proton's E2EE model. A stolen token or host gives access to everything. | Inherent / high | Loopback default, built-in TLS, hashed and expiring tokens, encrypted database, README warning. |
| R10 | Human verification or CAPTCHA at login blocks set-up on new IPs and servers. | Medium / medium | Surface details and stop (open question 2). |
| R11 | Toolchain is old: installed rustc 1.96, while mail-parser 1.x needs 1.98 and stable is 1.100.1. | Certain / low | `rust-toolchain.toml` pinned to 1.100.1 and `rust-version` declared. Fallback: mail-parser 0.11.9. |
| R12 | Memory on large attachments: the rpgp encrypt path buffers in memory. | Low / low | Upload cap of 25 MB, matching Proton. |
| R13 | Full resync on `Refresh` events or after re-login could change Proton ids, invalidating JMAP ids and client caches. | Low / medium | Keep the id map keyed on Proton id; on a true reset, bump all states so clients get `cannotCalculateChanges` and refetch. |
| R14 | FIDO2-only accounts can't log in. | Low / low | Clear error message; TOTP supported. |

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

## Open questions for you

1. **"Multiple mailboxes"**: I've read this as multiple Proton accounts in one
   instance (each a JMAP account), with each account's addresses as
   Identities (Bridge's "combined" mode). Do you also want Bridge's "split"
   mode, with one JMAP account per address?
2. **Human verification**: stop and show the details (as briefed), or also
   print the official `verify.proton.me` link so you can solve it yourself in
   a browser and re-run `login`? That is Bridge's documented flow.
3. **TLS (ADR 0004) and GUI (ADR 0005)**: OK as proposed?
4. **Keywords Proton can't store** (`$answered` set by a client, `$junk`,
   `$notjunk`, user keywords): keep them as a local-only overlay in SQLite
   (they won't reach other Proton clients), or reject them with
   `invalidProperties`?
5. **`Mailbox/set`** (create, rename or delete folders and labels): in v1
   (Phase 3), or later?
6. **Encryption-at-rest fallback**: if SQLCipher can't build statically,
   accept column-level encryption plus a plaintext FTS index (documented), or
   accept a dynamically linked binary instead?
