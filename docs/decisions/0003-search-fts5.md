# ADR 0003: Local full-text search with SQLite FTS5, not tantivy

Status: proposed · 2026-12-14

## Context
Proton can't search encrypted bodies server-side, so search must be local.
The brief suggested tantivy. tantivy 0.27 (MIT) is capable, but it keeps a
directory of segment files beside the database. Encrypting it needs a custom
`Directory` with chunked AEAD and gives up mmap, and its default build pulls
zstd-sys (research 04 §3).

## Decision
FTS5 in the same SQLCipher database: a contentless (`content=''`,
`contentless_delete=1`) table over subject, from, to/cc/bcc and body text,
keyed by our email rowid. `bm25` ranking. FTS5's `snippet()` and
`highlight()` don't work on contentless tables, so `SearchSnippet/get` builds
snippets in Rust from the cached (encrypted) body and the query terms. The index sits in the same transaction as metadata, so
there is no drift. Bodies are indexed when first fetched, and by an optional
rate-limited background indexer (Phase 5).

## Consequences
- One file, one transaction, encrypted by ADR 0002, no extra dependency.
- Mail whose body we never fetched can be searched only on metadata (subject,
  addresses) until the background indexer reaches it. Document this.
- Relevance is good enough for mail search. Revisit tantivy only if it isn't.
