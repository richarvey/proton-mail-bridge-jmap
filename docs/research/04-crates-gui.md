# 04 — Crate survey and GUI options

Research date: 2026-12-14. Data comes from the crates.io API (`/api/v1/crates/<name>`, generic UA). Feature and licence claims were checked against the published crate sources (`~/.cargo/registry/src`, fetched via a throwaway crate at `(scratch)/cratetest`), unless a claim says otherwise.
Installed toolchain: **rustc/cargo 1.96.0 (2026-05-25)**. Several current crates need a newer MSRV than this (flagged below). "Recent DLs" means crates.io `recent_downloads` (90 days).

## 1. Core crates

| Crate | Latest | Licence | Released | Recent DLs | MSRV | Fit |
|---|---|---|---|---|---|---|
| axum | 0.8.9 | MIT | 2026-04-14 | 203.6M | 1.80 | HTTP server for JMAP API, EventSource and the admin UI. Default choice. |
| tokio | 1.54.2 | MIT | 2026-12-11 | 373.6M | 1.85 | Runtime. Required by axum and reqwest. |
| tower-http | 0.7.1 | MIT | 2026-08-31 | 274.7M | 1.65 | Trace, compression, CORS, limit and timeout layers. |
| reqwest | 0.13.5 | MIT OR Apache-2.0 | 2026-09-08 | 319.9M | 1.85 | Proton API client. **See the TLS notes below.** |
| rustls | 0.23.49 | Apache-2.0 OR ISC OR MIT | 2026-12-11 | 343.6M | 1.71 | TLS for the client and for the server (aerc needs HTTPS, see §6). |
| rusqlite | 0.44.0 | MIT | 2026-12-10 | 82.6M | 1.89 | **Recommended** DB layer. `bundled` builds SQLite statically. |
| sqlx | 0.9.1 | MIT OR Apache-2.0 | 2026-11-18 | 70.8M | 1.94 | Async, but heavier (macros, an offline query cache). sqlx-sqlite 0.9.1 needs libsqlite3-sys `>=0.30.1,<0.41`, so it **cannot coexist** with rusqlite 0.44 (both link `sqlite3`). Not recommended. |
| refinery | 0.10.0 | MIT | 2026-10-02 | 4.2M | 1.92 | refinery-core 0.10 supports **rusqlite <=0.40 only**. Too far behind. Not recommended. |
| rusqlite_migration | 2.9.0 | Apache-2.0 | 2026-11-23 | 1.56M | 1.89 | Requires **rusqlite ^0.43**, so pin rusqlite 0.43.x (libsqlite3-sys 0.40) until it updates. Alternatively, a hand-rolled `user_version` migrator of about 30 lines avoids the dependency. |
| serde | 1.0.230 | MIT OR Apache-2.0 | 2026-12-08 | 524M | 1.71 | Yes. |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | 2026-12-07 | 529M | 1.71 | Yes. |
| clap | 4.6.10 | MIT OR Apache-2.0 | 2026-11-24 | 333M | 1.85 | CLI (derive). |
| tracing | 0.1.44 | MIT | 2025-12-18 | 340M | 1.65 | Yes. |
| tracing-subscriber | 0.3.23 | MIT | 2026-03-13 | 235M | 1.65 | Yes (env-filter, json fmt). |
| mail-parser | **1.0.5** | Apache-2.0 OR MIT | 2026-12-13 | 4.6M | **1.98** | MIME parsing. **1.x needs Rust 1.98, above the installed 1.96.** Either upgrade the toolchain or pin **0.11.9** (2026-09-09, no MSRV declared, builds on 1.96). |
| mail-builder | 2.0.1 | Apache-2.0 OR MIT | 2026-11-02 | 2.2M | none | MIME building for EmailSubmission/Email/set. |
| tantivy | 0.27.0 | MIT | 2026-10-17 | 6.5M | 1.88 | See §3. Not recommended for v1. |
| aes-gcm | 0.11.1 | Apache-2.0 OR MIT | 2026-08-21 | 99M | 1.85 | AEAD for field- or blob-level encryption. |
| chacha20poly1305 | 0.11.0 | Apache-2.0 OR MIT | 2026-06-28 | 57.5M | 1.85 | Alternative AEAD. XChaCha20 has a 24-byte nonce, so random nonces are safe, which makes it the better pick for per-row encryption. |
| age | 0.13.0 | MIT OR Apache-2.0 | 2026-12-01 | 5.3M | 1.87 | Pure Rust. Default feature is `legacy`. Good for export and backup encryption, not needed for the hot path. |
| argon2 | 0.6.0 | MIT OR Apache-2.0 | 2026-08-27 | 40M | 1.85 | Derives the KEK from a passphrase. |
| secrecy | 0.10.3 | Apache-2.0 OR MIT | **2024-10-09** | 71.5M | 1.60 | `SecretString`/`SecretBox`. Old but stable and widely used. |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | 2026-11-17 | 330M | 1.85 | Yes. |
| jmap-client | 0.4.5 | Apache-2.0 OR MIT | 2026-11-29 | 41k | none | Test client, see §4. |
| totp-rs | 6.0.0 | MIT | 2026-08-06 | 4.4M | 1.88 | Generates TOTP codes on the test side. |
| keyring | 4.2.0 | MIT OR Apache-2.0 | 2026-08-29 | 23.8M | 1.88 | GUI/desktop secrets only, see §5. |
| rust-embed | 8.14.0 | MIT | 2026-11-11 | 25M | 1.80 | Embeds admin-UI static assets in the binary. |

**Licence result:** every crate above is MIT, Apache, ISC or BSD-family, so all are AGPL-3.0-or-later compatible. Notes on transitive dependencies:
- webpki-roots is **CDLA-Permissive-2.0**. It is a data licence, so check it with `cargo-deny` policy if you use it. It is avoidable with rustls-native-certs.
- ring is `Apache-2.0 AND ISC` (OK).
- aws-lc-sys is `ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND ...`. No OpenSSL/SSLeay licence term appears in its crates.io metadata, so it is OK.
- sqlcipher-src is `MIT AND BSD-3-Clause AND blessing AND WTFPL` (OK).
- ksni is Unlicense (OK).
- Slint is a special case, see §7.

Recommend `cargo-deny` with an allow-list in CI.

### reqwest + rustls details (verified in reqwest-0.13.5/Cargo.toml)
- `default = ["default-tls","charset","http2","system-proxy"]`, where `default-tls = ["rustls"]`. reqwest 0.13 defaults to rustls, not native-tls.
- `rustls = ["__rustls-aws-lc-rs", "dep:rustls-platform-verifier", "__rustls"]`. **The `rustls` feature hard-wires the aws-lc-rs provider**, which compiles C code via aws-lc-sys.
- `rustls-no-provider` gives rustls with no crypto provider. Use it plus `rustls = { default-features=false, features=["ring", ...] }` and install the provider explicitly to avoid aws-lc-sys.
- OpenSSL is only pulled by `native-tls*` features. **With `default-features = false, features = ["rustls", ...]`, `cargo tree -i openssl-sys` reports no match.** openssl-probe appears, but it is pure Rust (it only finds CA paths).
- On Linux, rustls-platform-verifier uses rustls-native-certs plus rustls-webpki. It reads the system CA bundle and does not use OpenSSL. **A `scratch`/distroless Docker image therefore needs a CA bundle copied in** (or `SSL_CERT_FILE`). Otherwise, use webpki-roots via a custom rustls config.
- C code in the server build: aws-lc-sys (if using the `rustls` feature) and libsqlite3-sys (bundled). Both compile with `cc`, and both statically link. tantivy would add zstd-sys.

## 2. rusqlite `bundled` / FTS5 / SQLCipher (verified in libsqlite3-sys-0.41.0/build.rs)
- `bundled` compiles the amalgamation with `-DSQLITE_ENABLE_FTS5` (plus FTS3, JSON1, RTREE, STAT4, DBSTAT_VTAB) **unconditionally**. No extra feature is needed for FTS5.
- `bundled-sqlcipher` uses sqlcipher-src (SQLCipher 4.21.0 / SQLite 3.54.1). On non-Apple Unix it then emits `cargo:rustc-link-lib=dylib=crypto`. **That means it links the system libcrypto dynamically, which breaks a static binary.**
- `bundled-sqlcipher-vendored-openssl` adds `openssl-sys/vendored`, which builds OpenSSL from source via openssl-src 400.1.0 (OpenSSL 4.1.0, Apache-2.0). This links statically. Costs: it needs perl and make at build time, adds a slow build and a second crypto library, and brings OpenSSL into the tree.
- sqlcipher-src also ships libtomcrypt. libsqlite3-sys 0.41 only uses it for the wasm target (sqlite-wasm-rs). Natively, the only escape is `LIBSQLITE3_FLAGS=-DSQLCIPHER_CRYPTO_CUSTOM=...`, which requires supplying your own provider. Not found as a turnkey native option.
- **Recommendation:** avoid SQLCipher. Use app-level AEAD (XChaCha20-Poly1305) on sensitive columns and blobs, keyed by an Argon2id-derived KEK. Keep FTS5 tokens as the only plaintext-derived data, or use an FTS5 `contentless`/`contentless_delete=1` table so bodies are not stored twice. **Note that the FTS index itself still reveals terms.** If full-file encryption is a hard requirement, `bundled-sqlcipher-vendored-openssl` is the static-compatible route.

## 3. Search: tantivy vs SQLite FTS5
- tantivy 0.27 (MIT) has `pub trait Directory` in `src/directory/directory.rs`. Its methods are `get_file_handle`, `open_read`, `delete`, `exists`, `open_write`, `atomic_read`, `atomic_write`, `sync_directory`, `acquire_lock`, and `watch`. `FileHandle` (tantivy-common) requires random-access `read_bytes(range)`. A custom encrypting Directory is therefore possible (RamDirectory and MmapDirectory are in-tree examples). It needs a chunked or seekable AEAD layout (for example, fixed 64 KiB chunks, each sealed with a per-chunk nonce) and you lose mmap.
- tantivy's default features pull `mmap`, lz4_flex, and **zstd-sys (C)** via tantivy-columnar.
- tantivy adds a second storage location (a directory of segment files), which conflicts with "one SQLite file". You could store the segments inside SQLite via a custom Directory, but that adds more moving parts.
- **FTS5 via rusqlite `bundled`:** zero extra dependencies, same file, transactional with the mail metadata, and ranks with bm25. It is good enough for JMAP `Email/query` text and from/subject filters. **Recommend FTS5 for v1. Revisit tantivy only if relevance or performance demands it.**

## 4. jmap-client (Stalwart) for integration tests
- 0.4.5, `Apache-2.0 OR MIT` (both licence files ship in the crate), 2026-11-29.
- `Credentials::{Basic, Bearer}`. `connect(url)` GETs `{url}/.well-known/jmap` with an `Authorization` header and follows redirects only to `trusted_hosts`. There is nothing Stalwart-specific, so it works against any RFC 8620 server.
- It has an `accept_invalid_certs(bool)` option, which is useful for self-signed test TLS.
- Default features are `async`, `websockets`, and `aws_lc_rs`. A `ring` feature exists. It depends on reqwest 0.13 (rustls) and chrono.
- **Good as a dev-dependency for black-box tests.** It will exercise our session object, `Email/query`/`get`/`set`, EventSource and upload/download URL templates. Add raw-JSON tests too, for error cases jmap-client would never send.

## 5. keyring (desktop GUI secrets)
- 4.2.0, MIT OR Apache-2.0. The `v1` default feature gives: macOS Keychain, Windows Credential Manager, and on Linux **zbus-secret-service** (pure-Rust D-Bus, no libdbus).
- The crate docs say serious applications should depend on **keyring-core** plus the specific store crates rather than `keyring`.
- It needs a running Secret Service (GNOME Keyring or KWallet) on Linux, which is absent in Docker and on headless hosts. **Use it only in the `gui` build. The server/Docker build uses a passphrase, key file or env-provided KEK.**

## 6. Client compatibility: aerc and Thunderbird
- **aerc** has a native JMAP backend (`aerc-jmap(5)`, fetched from git.sr.ht doc/aerc-jmap.5.scd). It supports two source schemes:
  - `jmap://` = "JMAP over HTTPS using Basic authentication". It requires user:password.
  - `jmap+oauthbearer://` = "JMAP over HTTPS using OAUTHBEARER authentication". The username is ignored and the "password" is the token. In source (`worker/jmap/connect.go`) this calls go-jmap's `client.WithAccessToken(pass)`, which uses golang.org/x/oauth2. That is a **static access token sent as `Authorization: Bearer`**. There is no OAuth flow or refresh.
  - `source-cred-cmd` is supported, as is `outgoing = jmap://` for sending (needs the `urn:ietf:params:jmap:submission` capability). Optional settings are `cache-state`, `cache-blobs`, `use-labels` and `server-ping`.
  - **Our bearer-only v1 is compatible via `jmap+oauthbearer://:TOKEN@host:port/.well-known/jmap`.**
  - **Gotcha:** `configure.go` forces `u.Scheme = "https"`, so **aerc cannot talk plain HTTP**. Even on 127.0.0.1 we must serve TLS (rustls server, for example tokio-rustls/axum-server, with a generated self-signed certificate that the user trusts via SSL_CERT_FILE or the system store) or sit behind a TLS proxy. This is a v1 requirement.
  - Optionally, accept Basic auth (any username, token as password) to support plain `jmap://`.
- **Thunderbird desktop:** no JMAP support. The roadmap (roadmaps.thunderbird.net/en-CA/desktop, last updated 2026-10-22) lists under Planned: "Add support for the JMAP protocol. This will be a priority in 2027 as Thundermail opens to the public and leverages JMAP." According to its roadmap, the iOS app has JMAP exploration in progress, with IMAP prioritised.

## 7. GUI options

| Option | Version / licence | Linux runtime deps | Fully static? | Tray | Screen reader | Notes |
|---|---|---|---|---|---|---|
| egui/eframe | 0.38.0, MIT OR Apache-2.0, 2026-12-01, MSRV 1.95 | winit dlopens X11/Wayland/xkbcommon; wgpu (default) or glow dlopens Vulkan/GL | No (needs dlopen; static musl cannot dlopen) | Not built in. Add tray-icon (GTK3 + libappindicator) or ksni (pure Rust SNI) | **Yes**: `accesskit` is a default feature (AT-SPI on Linux, UIA on Windows, NSAccessibility on macOS) | Immediate mode, quick to build simple admin forms, mature. |
| iced | 0.14.0, MIT, 2025-12-07 | winit plus wgpu/tiny-skia | No | Not built in | **Not found**: no accesskit dependency in iced, iced_winit or iced_widget 0.14 | Elm-style. Last release is a year old. Weak on accessibility. |
| Slint | 1.19.1, `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0`, MSRV 1.95 | winit backend plus femtovg/software renderer | No | **Built in**: `system-tray` default feature, ksni on Linux, muda on macOS/Windows | **Yes**: `accessibility` default feature (accesskit 0.25) | Licence: the GPL-3.0-only option is combinable with AGPL-3.0 (GPLv3 §13 and AGPLv3 §13 explicitly permit linking). **But because it is "-only", the combined work is pinned to v3 and the project's "or-later" cannot be exercised while Slint is linked.** Avoid the royalty-free licence (extra terms). Flag for legal sign-off. |
| Tauri | 2.13.1, Apache-2.0 OR MIT | **webkit2gtk-4.1 + GTK3 + libsoup** (dynamic, large); WebView2 on Windows | No | Yes (tray-icon/muda) | Through the webview (good) | Heaviest option: a JS/HTML toolchain plus a separate frontend build. Conflicts with "fewest moving parts". |
| **Local web UI on the same axum server** (127.0.0.1 admin page, assets embedded via rust-embed) | none new | **None**: the user's browser | **Yes**: the same static binary | No (could add an optional tray icon that opens the browser) | **Best**: native browser accessibility with semantic HTML (target WCAG 2.2 AA) | Works in Docker and headless (port-forward or SSH tunnel). One codebase serves CLI, desktop and server. Needs auth on the admin endpoints (a session cookie bound to 127.0.0.1, plus CSRF tokens). |

Static-linking facts:
- Every native toolkit above reaches X11, Wayland, GL and Vulkan via `dlopen`. A musl static binary cannot dlopen. A glibc `crt-static` binary is fragile with dlopen and NSS.
- **So a fully static GUI binary is not achievable in practice. A GUI build must be a normal dynamically linked glibc binary (or a macOS/Windows build).**
- The server/Docker build stays fully static only if GUI crates are behind a cargo feature.

### Recommendation
1. **Primary "GUI" = local web admin UI served by the same axum process** (`/admin` on 127.0.0.1). It covers account add/remove (multi-account), Proton login including 2FA/CAPTCHA prompts, per-account status, bearer-token issue and revoke, aerc/client config snippets, and logs.
   - Zero new native deps, works in Docker, and has the best accessibility.
   - One code path for CLI and GUI (both call the same internal service API).
   - This matches the Bridge's functions without its Qt dependency.
2. **Optional thin desktop shell behind `--features gui`** (off by default; Docker/CI build `--no-default-features`):
   - **eframe** (accessible via AccessKit, permissive licence) plus **ksni** for a pure-Rust Linux tray, or tray-icon for macOS/Windows.
   - Either render native egui settings screens, or simply show a tray icon with "Open dashboard", "Pause sync" and "Quit" that opens the browser at the admin UI. The latter is far less code and keeps one UI.
   - keyring lives behind the same `gui` feature.
   - Release two artefacts: `jmap-bridge` (static musl/`crt-static`, headless) and `jmap-bridge-desktop` (dynamic, `gui` feature).
3. Do not choose Tauri (webkit2gtk, a JS toolchain, more moving parts) or iced (no screen-reader support found).
4. Slint is technically attractive (built-in tray and accessibility) but its GPL-3.0-only licence pins the AGPL "or later" clause. Only consider it with explicit licence sign-off.

## 8. Static build check (performed)
Throwaway crate `(scratch)/cratetest/st`. Dependencies: reqwest 0.13 (`default-features=false`, features `rustls` and `json`), rusqlite 0.44 `bundled`, tokio. Build command: `RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --target aarch64-unknown-linux-gnu` on rustc 1.96.

Results:
- Built in 3m36s (4 cores; aws-lc-sys dominates the build time).
- `file` reports "statically linked" and `ldd` reports "not a dynamic executable".
- Release size is **8.25 MB unstripped**.
- At runtime it created an FTS5 table and ran a MATCH query (1 row). `PRAGMA compile_options` includes ENABLE_FTS5, ENABLE_FTS3, ENABLE_RTREE and ENABLE_STAT4. It also built a reqwest client.

The only change needed is the static flag. Two caveats:
- Static glibc still uses NSS for `getaddrinfo`, so prefer a `*-linux-musl` target (not installed here, not tested) or hickory-dns for release builds.
- No TLS handshake was tested.
