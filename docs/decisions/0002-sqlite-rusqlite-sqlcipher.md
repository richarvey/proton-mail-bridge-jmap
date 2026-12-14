# ADR 0002: SQLite via rusqlite, encrypted at rest with SQLCipher

Status: accepted · 2026-12-14

## Context
We need one SQLite file holding metadata, the change log, the body cache, the
search index, token hashes and Proton secrets. The service holds decrypted mail,
so the brief asks for the body cache and index to be encrypted at rest, or for
the docs to say why not. Subjects, senders and recipients are sensitive too.

Options (research 04 §1–2):
- **sqlx**: async, but sqlx-sqlite 0.9.1 needs libsqlite3-sys <0.41 and can't
  coexist with current rusqlite. It also has macros and an offline cache.
  Rejected.
- **rusqlite `bundled`**: static, FTS5 compiled in, sync API (run on a
  dedicated DB thread or `spawn_blocking`). Chosen.
- Encryption options:
  1. *App-level AEAD on columns/blobs.* Leaves FTS5 tokens and every
     sortable or filterable column (dates, subjects, addresses) in plaintext,
     or makes them unqueryable. Rejected as the main mechanism.
  2. *SQLCipher*, `bundled-sqlcipher-vendored-openssl`: whole-file encryption
     covering pages, the WAL and the FTS index. It builds OpenSSL (Apache-2.0)
     from source and links statically, which needs perl and make at build
     time. `bundled-sqlcipher` (without vendoring) links the system libcrypto
     dynamically and breaks the static binary.
  3. *tantivy plus a custom encrypting Directory*: a second store and more
     code. Rejected (ADR 0003).

## Decision
rusqlite with `bundled-sqlcipher-vendored-openssl`. A hand-rolled
`PRAGMA user_version` migrator with SQL files embedded via `include_str!`
(rusqlite_migration pins an older rusqlite). WAL mode. One writer connection
on a dedicated thread, plus a small pool of read connections.
Key from `PMBJ_KEY_FILE` or Argon2id(`PMBJ_PASSPHRASE`), handed to SQLCipher
as a raw key (`PRAGMA key = "x'…'"`) so SQLCipher's own KDF doesn't run twice.
Proton secrets are also sealed with XChaCha20-Poly1305 under an HKDF subkey.

## Consequences
- Builds need perl, make and a C compiler, and take longer (CI caches it).
- The **Phase 1 spike must prove** that a musl static build with vendored
  OpenSSL works for x86_64 and aarch64. **Agreed fallback** (Phase 0 review)
  if it doesn't: keep the static binary, use plain SQLite, and encrypt
  sensitive fields and blobs (bodies, secrets, cached attachments) with
  XChaCha20-Poly1305. The FTS index and the sortable or filterable metadata
  stay plaintext, and the README says so plainly.
- A lost key means the database is unrecoverable. Recovery is a fresh login
  and full resync; Proton holds the source of truth.
