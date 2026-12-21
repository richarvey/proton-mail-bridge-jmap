# proton-mail-bridge-jmap — architecture

Status: **v1 built (Phases 1–6), 2026-12-14.** Section 14 lists where the build differs from the plan.

An unofficial, self-hosted service that logs in to one or more Proton Mail
accounts and serves them over JMAP (RFC 8620 core, RFC 8621 mail) so that
JMAP clients can read, organise, search and send Proton mail. Not affiliated
with or endorsed by Proton AG.

Evidence for every claim about Proton, Bridge or a crate is in
[`docs/research/`](research/), with file:line references against these
pinned upstream commits:

| Source | Commit | Licence | Used for |
|---|---|---|---|
| ProtonMail/proton-crypto-rs | `3f28b875` (2026-11-11) | MIT | OpenPGP, SRP, key unlock, send preferences (linked as crates) |
| ProtonMail/go-proton-api | `5efde1c6` (2026-12-11) | MIT | REST endpoints and types (ported), fake server (tests only) |
| ProtonMail/proton-bridge | `36d7b6a6` (2026-11-06) | GPL-3.0 | Behaviour reference: sync, events, labels, send pipeline |
| ProtonMail/WebClients | `2de0bac` | GPL-3.0 | Fact check only: `ConversationID`, conversation endpoints |

## 1. Shape of the system

```
 JMAP clients (aerc, …)        operator's browser            operator's shell
        │ HTTPS + Bearer              │ HTTPS + session cookie        │
        ▼                             ▼                              ▼
 ┌──────────────────────── one process, one binary ─────────────────────────┐
 │  http (axum + rustls)                                                     │
 │   ├─ /.well-known/jmap, /jmap/api, /jmap/upload, /jmap/download,          │
 │   │  /jmap/eventsource                     ──▶ jmap crate                 │
 │   └─ /admin (web UI, loopback-only by default) ──▶ same service API as CLI│
 │                                                                           │
 │  jmap ── reads ──▶ store (SQLite: metadata, change log, body cache, FTS5) │
 │    │                      ▲                                               │
 │    └── writes/sends ──▶ engine (per-account workers) ──events/sync──┘     │
 │                           │  sync, event loop, write-through, send        │
 │                           ▼                                               │
 │                     proton-client (reqwest + rustls; SRP via proton-srp;  │
 │                     OpenPGP via proton-crypto, pure-Rust rpgp backend)    │
 └───────────────────────────┬───────────────────────────────────────────────┘
                             ▼
                      Proton REST API (mail.proton.me/api)
```

**Change from the brief:** the proposed diagram had no home for sync,
the event loop, write-through and the send pipeline. They sit between
`proton-client` (HTTP and types only) and `jmap` (protocol only), so they get
their own crate, `engine`. That keeps `proton-client` a thin, testable port of
go-proton-api and keeps `jmap` free of Proton knowledge.

## 2. Workspace layout

```
Cargo.toml                    workspace, [workspace.package], pinned deps
crates/
  common/        APP_NAME, APP_VERSION, x-pm-appversion, user agent
  proton/        Proton REST client (auth, read, write, send) + crypto (key unlock,
                 decrypt, send packages, contact-card verification)
  store/         SQLCipher schema + migrations, sealed secrets, tokens, change log,
                 mailboxes/emails/threads, body cache, FTS5 search, submissions
  engine/        account manager, login, sync, event loop, write-through, drafts,
                 import, send preferences and send pipeline
  jmap/          session, envelope, dispatch, back-references, methods, push
  web/           admin UI (server-rendered HTML, no JS)
  server/        builds and runs the server (engine, routes, TLS); shared by both binaries
  bin/           the `proton-mail-bridge-jmap` binary: clap CLI
  desktop/       the `proton-mail-bridge-jmap-desktop` tray app (macOS, Linux, Windows)
  keychain/      the database key in the OS keychain (desktop app; CLI `keychain` feature)
  testkit/       test helpers for the fake Proton server (dev only)
tests/fake-proton/   Go main wrapping go-proton-api's fake server (Docker, tests only)
```

The separate `search` crate in the brief is folded into `store`: with
FTS5 the index lives in the same SQLite file and transaction as the metadata
(ADR 0003). The project name lives in `crates/common` (`APP_NAME`) and in
the `[[bin]] name`; a rename touches those two lines.

House rules: no `.unwrap()`/`.expect()` outside tests, files kept under
roughly 300 lines, `cargo fmt` and `clippy -D warnings` clean, British English.

## 3. Build artefacts

| Artefact | Features | Linking | Where |
|---|---|---|---|
| `proton-mail-bridge-jmap` | default (no `gui`) | **fully static** (`x86_64/aarch64-unknown-linux-musl`) | Docker, servers, headless desktops |
| `proton-mail-bridge-jmap-desktop` | `gui` | dynamic (needs X11/Wayland, D-Bus) | Linux/macOS/Windows desktops |
| desktop packages | CLI with `keychain` | DMG (universal, notarised), Windows zip (SignPath), tarball, Flatpak | `docs/releasing.md`, ADR 0007 |

**Correction to the brief:** "one statically linked binary" and "a GUI like
Bridge's" cannot both hold for a native GUI. Every native toolkit reaches
X11/Wayland/GL via `dlopen`, which a static musl binary cannot do
(research 04 §7). Resolution (ADR 0005): the GUI is a **web admin UI served
by the same static binary**, so the static build has the full GUI feature set.
An optional, feature-gated desktop build adds only a tray icon and OS keychain
storage; it is a convenience, not a second UI.

## 4. Accounts and "multiple mailboxes"

Decided 2026-12-14: works like the official Bridge.

- One process serves **any number of Proton accounts**. You log in to each
  with its own Proton credentials (`login`, or Add account in the admin UI).
- Each Proton account becomes one **JMAP account**, and the login **issues
  separate client credentials for that account**: a bearer token, shown
  once, plus a ready-made aerc `source`/`outgoing` snippet. This is the
  equivalent of Bridge's per-account bridge password. A token is scoped to
  exactly one account, so a mail client set up with it sees only that
  mailbox. More tokens per account (one per device) come from
  `token create --account <email>`.
- A Proton account's addresses (aliases, custom domains) are **JMAP
  Identities** in that account, like Bridge's default "combined" mode. Split
  mode (one account per address) is not in v1.
- Removing an account (`logout <email>` or the admin UI) revokes its tokens,
  logs out the Proton session and deletes its cached data.

## 5. Proton layer

### 5.1 Crypto (research 01)

- Crates, from crates.io, pinned exactly: `proton-crypto-account = "=0.20.1"`
  and `proton-crypto = "=0.14.1"`, both with `default-features = false,
  features = ["rustpgp"]`. These pull `proton-srp` and `proton-rpgp`
  transitively. The default feature `gopgp` builds Go via `gopenpgp-sys`
  (`gopenpgp-sys/build.rs:137`); every crate in our workspace that names
  these must disable defaults, or feature unification re-enables Go. CI
  asserts `cargo tree -i gopenpgp-sys` is empty.
- Verified: the pure-Rust build compiles with no Go installed and its 93
  upstream tests pass. They cover session-key encrypt and decrypt, split
  messages, detached and inline signatures, SRP and key unlock (research 01 §2).
- Coverage: decrypt plus verify, encrypt to many keys, detached/inline sign,
  session keys and `encrypt_session_key` (key packets per recipient), split
  key/data packets for attachments, armor, and passphrase-locked key import.
  None of it is `todo!()` (research 01 §3).
- Caveat: streaming *encryption* buffers in memory. That is acceptable for
  mail-sized payloads; it is a memory cap to enforce on uploads (§7).
- Key unlock: `Salts::salt_for_key` → bcrypt → last 31 chars; then
  `UserKeys::unlock` and `AddressKeys::unlock` (token + signature path). We write
  the orchestration that go-proton-api's `unlock.go:12-41` does, adding Go's
  `Active` filter, which the Rust code lacks (research 01 §4).
- Send preferences: `proton-crypto-account` ships Proton's own decision logic,
  `EncryptionPreferences::from_key_model_and_settings`
  (`keys/recipient.rs:541`, MIT). We use it instead of porting Bridge's GPL
  `smtp_prefs.go`.

### 5.2 REST client (research 02)

Ported from go-proton-api (MIT, attribution in `NOTICE` and file headers).
Base URL `https://mail.proton.me/api`, configurable.

| Phase | Calls |
|---|---|
| 1 auth | `POST /auth/v4/info`, `POST /auth/v4` (SRP, server proof checked), `POST /auth/v4/2fa` (TOTP only; FIDO2 out of scope v1), `POST /auth/v4/refresh`, `DELETE /auth/v4`, `GET /core/v4/users`, `GET /core/v4/addresses`, `GET /core/v4/keys/salts` |
| 2 read | `GET /core/v4/labels?Type=1,3,4`, `POST /mail/v4/messages` + `X-HTTP-Method-Override: GET` (metadata pages ≤150, `Desc` + `EndID` keyset), `GET /mail/v4/messages/{id}`, `GET /mail/v4/messages/count`, `GET /mail/v4/attachments/{id}`, `GET /core/v4/events/latest`, `GET /core/v4/events/{id}` (follow `More`), `GET /mail/v4/settings` |
| 3 write | `PUT /mail/v4/messages/{read,unread,label,unlabel,delete,forward,unforward}` (≤150 ids each), `POST /mail/v4/undoactions`, `POST /mail/v4/messages` (draft), `PUT /mail/v4/messages/{id}` (draft update), `POST /mail/v4/messages/import` (≤10 msgs / 50 MB) |
| 4 send | `GET /core/v4/keys?Email=`, `POST /mail/v4/attachments` (multipart), `POST /mail/v4/messages/{draftId}` (packages), contacts: `GET /contacts/v4/emails?Email=` + `GET /contacts/v4/{id}` (go-proton-api `contact.go:16,129`) for pinned keys and per-contact scheme from the signed vCard |

Behaviour that is part of the client:
- Headers: `x-pm-appversion` from config (§9), `x-pm-uid`, `Authorization: Bearer`.
- Retries: 429/503 honour `Retry-After` (integer seconds) plus jitter, then
  exponential back-off, capped. One automatic refresh-and-replay on 401. 400/422
  from refresh → account needs re-login (go-proton-api `client.go:123-215`).
- Global per-account concurrency limit (default 4) and a token bucket.
- Errors: 9001 human verification → stop and surface (§9); 5001/5003 app
  version → stop and report; 8002 wrong password; 10013 refresh invalid.
- The `Date` header feeds the crypto clock (`crypto_clock().set_provider`).
- `ConversationID`: present on real API message metadata
  (WebClients `interfaces/mail/Message.ts:63`) but missing from go-proton-api's
  types and fake server. We parse it as `Option<String>` (§6.3).

## 6. Data model

### 6.1 Mailboxes (Proton labels/folders)

| Proton label | ID | JMAP role | Exposed |
|---|---|---|---|
| Inbox | 0 | `inbox` | yes |
| Drafts | 8 | `drafts` | yes |
| Sent | 7 | `sent` | yes |
| Trash | 3 | `trash` | yes |
| Spam | 4 | `junk` | yes |
| Archive | 6 | `archive` | yes |
| All Mail | 5 | `all` | yes |
| Starred | 10 | `flagged` (RFC 8457) | no; maps to `$flagged` |
| Scheduled | 12 | — | yes, read-only |
| AllDrafts 1, AllSent 2, Outbox 9 | — | — | no (Bridge hides them too) |
| user folders (type 3) | — | none | yes, with `parentId` from `ParentID` |
| user labels (type 1) | — | none | yes |

- Folders are exclusive and labels aren't. The server enforces exclusivity
  when a message is labelled into a folder (Bridge `connector.go:625-697`).
  `Email/set` validates first: at most one folder-or-system-folder in
  `mailboxIds`. Messages can't be added to or removed from All Mail or
  Scheduled, and Inbox↔Sent moves are refused (Bridge does the same).
- `Mailbox/set` (create, rename, reparent and delete user folders and labels
  via `POST/PUT/DELETE /core/v4/labels`) is **in v1, Phase 3** (decided
  2026-12-14). System mailboxes can't be changed.

### 6.2 Email

- `id`: our opaque id (see 6.4). `blobId`: an id for the decrypted RFC 5322
  message we rebuild.
- `keywords`: `$seen` ⇄ `!Unread` · `$flagged` ⇄ label 10 · `$draft` ⇄ no
  Received/Sent flag · `$answered` ⇐ `IsReplied || IsRepliedAll` ·
  `$forwarded` ⇄ `IsForwarded` (settable via `/forward`/`/unforward`).
- **`$answered` can't be set through the API.** The server sets it when a
  draft created with `ParentID` + `Action=Reply` is sent. Our submission path
  always sets `ParentID`, so replies made through us get it. A client that sets
  `$answered` directly gets a local overlay, kept until the server's value
  catches up.
- **Local keyword overlay**, decided 2026-12-14: keywords Proton can't store
  (`$answered` set by a client, `$junk`, `$notjunk`, `$phishing`, user
  keywords) are kept in SQLite per email and merged into `keywords`. They
  are not visible to other Proton clients; the README says so.
- Header-level properties (`subject`, `from`, `to`, `receivedAt`, `size`,
  `hasAttachment`, `preview`) come from cached metadata. `preview` and
  `bodyValues` need the decrypted body: fetched on demand, then cached
  (encrypted at rest, §8).

### 6.3 Threads

- With `ConversationID` (real API): thread = conversation.
- Without it (fake server, or if the field is ever absent): a local fallback
  that links by `In-Reply-To`/`References` → `ExternalID`, as Bridge's parent
  lookup does, with the message as its own thread when no link is found.
- Thread ids are our opaque ids, mapped like all others.

### 6.4 IDs and state

- Every JMAP id (Mailbox, Email, Thread, Identity, EmailSubmission, blob) is
  an opaque, stable, server-generated id stored in `id_map(account, kind,
  jmap_id, proton_id)`. Proton ids never leave the server.
- Per account and per type (`Mailbox`, `Email`, `Thread`, `Identity`,
  `EmailSubmission`), a monotonically increasing `modseq`. Every created,
  updated or destroyed row writes `changelog(account, type, modseq, id, op)`
  in the same transaction as the data change.
- The JMAP `state` string is the modseq, encoded opaquely. `/changes` reads
  the change log since a modseq and collapses multiple ops per id per the RFC.
  The log is pruned to a configured horizon (default 30 days or 100k entries);
  asking for a state older than the horizon returns `cannotCalculateChanges`.
- Proton event ids are stored per account for resuming and are never exposed.
- `Email/queryChanges`: supported for the default sort (`receivedAt desc`)
  with no text filter, via the change log. Other queries return
  `cannotCalculateChanges`, which RFC 8620 §5.6 allows.

## 7. Engine

Per account: one tokio task group (sync, event loop, writer) plus a shared
HTTP client and rate limiter.

- **Initial sync**, checkpointed in the store so it can resume:
  1. labels;
  2. the event id at sync start;
  3. message metadata, newest first, 128 per page with an `EndID` cursor;
  4. replay events from the saved id (this makes event application idempotent,
     as in Bridge `imapservice/service.go:463-524`).
  Bodies are **not** prefetched by default. `Email/get` fetches and decrypts
  on demand and caches. An optional background "index bodies" job (Phase 5)
  fetches bodies under rate limits so search covers old mail.
- **Event loop**: poll every 20 s plus jitter (configurable). Follow `More`.
  Apply in Bridge's order: Refresh, User, Address, Label, Message. Store the
  new event id only after the whole batch commits. `Refresh & 1` (mail) → full
  resync of that account (keep id mappings where Proton ids survive).
- **Applying events**: events carry absolute state (full label set and flags),
  so applying one is idempotent. Each row compares old against new and writes a
  change-log entry only when something JMAP-visible changed. This removes the
  "write → event echo" duplicates without needing an echo filter.
- **Write-through** (Phase 3): `Email/set` validates, calls Proton, then
  applies the confirmed change to the store immediately (so the client sees
  its own write at once). The later event is a no-op by the comparison above.
- **Send** (Phase 4): §10.

## 8. Storage and security model

- One SQLite file, `data.db` (WAL), opened with **SQLCipher** (ADR 0002), so
  metadata, cached bodies, the FTS5 index, token hashes and Proton secrets are
  all encrypted at rest as one unit.
- The operator supplies the key: `PMBJ_KEY_FILE` (32 random bytes, recommended
  for Docker secrets) or `PMBJ_PASSPHRASE` (Argon2id → 32 bytes, salt stored
  beside the database). Without the key the service won't start. The desktop
  build can keep the key in the OS keychain instead.
- Proton secrets (UID, access and refresh tokens, salted key passphrase) are
  additionally sealed with XChaCha20-Poly1305 under a subkey, so they never
  sit in plaintext pages in memory-mapped SQLite cache or in a debug dump of
  the db. They are held in `secrecy::SecretBox` in memory and zeroised on drop.
- Logging: `tracing` with a redaction layer. Message content, subjects,
  addresses, tokens and keys are never logged. Ids are logged only as our
  opaque ids.
- **The trust boundary moves here.** Decrypted mail is served to anyone holding
  a valid bearer token. The README must say plainly that Proton's end-to-end
  encryption ends at this process.
- Network: binds to loopback (`127.0.0.1`) by default; port configurable.
  TLS is built in (ADR 0004) because aerc refuses plain HTTP.
- JMAP auth: bearer tokens only. Tokens are 32 random bytes shown once; the
  store keeps SHA-256(token) (high-entropy secret, no slow hash needed), name,
  account scope, created/last-used/expiry, revoked flag. Compared in constant
  time. Basic auth is refused.
- Admin UI: loopback-only by default, separate login (an admin password set by
  the CLI), `SameSite=Strict` cookie, CSRF tokens, strict CSP, no inline
  script. Built to WCAG 2.2 AA.
- Limits: request size, `maxCallsInRequest`, `maxObjectsInGet/Set`, upload
  size (default 25 MB, Proton's attachment limit) and concurrency are all
  advertised in the session object and enforced.

## 9. Proton policy compliance

- `x-pm-appversion`: from config. The default is
  `external-mail-proton_mail_bridge_jmap@<version>-alpha`, following Proton's published shape for
  third-party clients, `external-<product>-<name>@<semver>-<channel>` with the
  name in lowercase and underscores (Proton Drive SDK README, "Operational
  requirements"; Proton forbids clients that masquerade as first-party apps).
  The earlier `<os>-<app>@<semver>` form got 400/2064 "Invalid section name".
  This one passes `/tests/ping` but real endpoints answer 400/5002 "Invalid
  app version" (2026-12-21), so login is still blocked (risks R1). It never claims to be `bridge`,
  `web-mail` or any other official app. **5001/5002/5003/2064 → stop and report; no
  fallback string.**
- User-Agent: `proton-mail-bridge-jmap/<version> (unofficial; +<repo URL>)`.
- Human verification (9001), decided 2026-12-14: the CLI and admin UI print
  the official link `https://verify.proton.me/?methods=<m>&token=<token>`
  (Bridge `internal/hv/hv_default.go:28-32`) and stop. The operator completes
  it in their own browser, then confirms in the CLI or UI. Only then do we
  retry the login once, with `x-pm-human-verification-token` and
  `-token-type`. We never touch the challenge itself. A second 9001 stops
  the login.
- CAPTCHA is never solved or automated.
- FIDO2-only accounts: not supported in v1; reported clearly at login.

## 10. Send pipeline (Phase 4)

Behaviour follows Bridge; code comes from MIT sources only (research 03 §A):

1. `EmailSubmission/set` names an Email (usually a draft we hold) and an
   `identityId`. The identity must be an enabled address with `Send` set.
2. Build the outgoing message from the Email (mail-builder). Envelope `rcptTo`
   recipients missing from To/Cc are added to Bcc. **We strip `Bcc:` from MIME
   bodies.** Bridge doesn't (research 03 §A.5); we think that leaks Bcc in
   PGP/MIME and ClearMIME bodies, so we deviate on purpose.
3. Find `ParentID` from `In-Reply-To`/`References` via our id map and
   `ExternalID`. Choose `Action` (Reply / ReplyAll / Forward) as Bridge does.
4. Create the Proton draft: text/html or text/plain body, encrypted with the
   address's primary key. Upload attachments: each signed detached, split into
   key and data packets. Keep each attachment's session key.
5. Per recipient: `GET /core/v4/keys` plus contact pinned keys and settings →
   `RecipientPublicKeyModel` → `EncryptionPreferences` (proton-crypto-account)
   → scheme: Internal 1, PGP/Inline 8, PGP/MIME 16, Clear 4, ClearMIME 32.
   Proton never produces scheme 2.
6. Build at most three packages (html, plain, mime) as go-proton-api's
   `message_send_types.go` does. Per-recipient key packets for 1/8/16; clear
   session keys for 4/32; `Signature=1` for MIME recipients.
7. `POST /mail/v4/messages/{draftId}`. The sent copy arrives in Sent through
   events. A **send recorder**, keyed on a hash of the message plus the
   recipient set and kept for 30 minutes, makes a client's later
   `Email/set create` into Sent, or `onSuccessUpdateEmail`, resolve to the
   server's copy instead of importing a duplicate.

## 11. Testing

- Unit tests per crate: SRP vectors, key unlock against fixtures, package
  building (decrypt our own packages with test recipient keys), JMAP envelope
  and back-references, change-log collapse rules, keyword and mailbox
  validation.
- **Fake server**: `tests/fake-proton/` is a ~100-line Go `main` using
  go-proton-api's `server.New(WithTLS(false), WithListener(0.0.0.0:8080))`
  and a tiny HTTP seeding endpoint (create user/address/label, import
  messages). It is built and run in Docker (`golang:1.26` → distroless) by
  `docker compose -f tests/compose.yaml`. Rust integration tests (feature
  `fake-proton`, skipped without Docker) log in with real SRP and drive the
  JMAP side with **Stalwart's `jmap-client`** (Apache-2.0/MIT) plus raw JSON
  for error cases.
- Gaps in the fake server, covered by in-process axum mock servers with
  recorded responses: 2FA, human verification (9001), `ConversationID`,
  undo actions, `Stale` listing, external send delivery and package
  validation (the fake server silently drops non-internal packages), and
  app-version rejection for our header shape (the fake splits on `_`).
- The fake server also lets us test 429 + `Retry-After`, 503 offline,
  forced 401 refresh, `More` paging and `Refresh` events.
- Real-account testing only with credentials you supply through env vars,
  and sending only to your own address after asking.

## 12. Phases (adjusted)

0. Research and plan (this document). **Stop for review.**
1. Workspace, CLI skeleton, config, SQLCipher store + migrations, secret
   sealing, SRP + TOTP + refresh, key unlock, app-version and HV handling,
   fake-server harness, static musl build check in CI. Admin UI shell (login
   only).
2. Sync, event loop, change log; session resource, Mailbox/Email/Thread
   get/changes/query, Email/queryChanges (simple case), blob download,
   bearer tokens (CLI + admin UI), built-in TLS.
3. Email/set: keywords, moves, destroy, drafts; local keyword overlay;
   undo-on-partial-failure; Mailbox/set.
4. Identity/get, upload, EmailSubmission/set, contacts for pinned keys,
   send recorder.
5. FTS5 search, background body indexer, text filters, SearchSnippet/get.
6. EventSource push, Dockerfile, compose, README, Forgejo Actions, the
   desktop tray build.

## 13. Review decisions

Phase 0 review answers (2026-12-14) are recorded at the end of
[`risks.md`](risks.md) and folded into the sections above.

## 14. Changes from the plan (as built)

- **Crates:** `proton-crypt` was folded into `proton` (`crypto.rs`,
  `crypto_send.rs`). proton-crypto exposes its pure-Rust provider only as
  `impl PGPProviderSync`, so all crypto sits behind our object-safe
  `MailCrypto`/`SendCrypto` traits. A `testkit` crate holds fake-server helpers.
- **TLS provider:** aws-lc-rs instead of ring (rustls 0.23.48 deprecated its
  ring provider for lacking post-quantum key exchange). Outgoing and incoming
  TLS prefer X25519MLKEM768; verified with `openssl s_client`. ADR 0004 amended.
- **Threads without `ConversationID`:** each message is its own thread. JMAP's
  `threadId` is immutable and the fake server's metadata has no
  In-Reply-To/References, so linking later is not allowed. The real API's
  `ConversationID` is used when present.
- **Send preferences:** Bridge's decision table is implemented directly
  (`engine/src/send_prefs.rs`) rather than through proton-crypto-account's
  `EncryptionPreferences`, whose key model expects the newer
  `/core/v4/keys/all` response that go-proton-api does not document. Contact
  cards are verified with proton-crypto-account's card API; a card that fails
  verification blocks the send.
- **`using` capabilities:** unknown `urn:ietf:params:jmap:*` capabilities are
  ignored instead of rejected, because real clients (Stalwart's jmap-client)
  list every capability they know. Non-IETF unknown capabilities are rejected.
- **Mailbox/set:** a new top-level mailbox is a Proton label unless the client
  sends the private property `isFolder: true` or a `parentId`.
- **Drafts and sending:** a JMAP create or import into Drafts becomes a real
  Proton draft (body encrypted to the address key, attachments uploaded). Any
  other import uses Proton's import with go-proton-api's whole-message PGP/MIME
  wrapping. `EmailSubmission/set` sends the Proton draft; a client's later copy
  into Sent resolves to Proton's own sent copy via the send recorder.
- **Fake server:** the Docker build patches go-proton-api's server to use a
  10-byte SRP salt (the real API's size, enforced by proton-srp) and the
  harness serialises key generation. See `tests/fake-proton/README.md`.
- **Desktop tray app:** `crates/desktop`, binary `proton-mail-bridge-jmap-desktop`
  (see ADR 0005 update). Serving moved into `crates/server` so the CLI and the
  desktop app share one code path.
- **Desktop packages:** each holds the tray app and the CLI; the CLI reads the
  tray app's keychain key (`crates/keychain`). Built by
  `.github/workflows/release.yml`; see ADR 0007 and `docs/releasing.md`.
