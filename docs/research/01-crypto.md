# 01 — Proton crypto in Rust (proton-crypto-rs) for a Go-free, static Rust bridge

Sources: `refs/proton-crypto-rs` @ 3f28b875 (2026-11-11), `refs/go-proton-api`.
Paths below are relative to each repo root (PCR = proton-crypto-rs, GPA = go-proton-api).
Verified locally on aarch64 Linux with cargo 1.96.0 and **no `go` binary on PATH**.

## 1. Crates, versions, licences, crates.io

| crate | repo version (Cargo.toml) | latest on crates.io (2026-12-14) | licence | role |
|---|---|---|---|---|
| proton-crypto | 0.15.0 (PCR proton-crypto/Cargo.toml:3) | 0.14.1 (2026-10-08) | MIT | backend-agnostic OpenPGP + SRP API (`PGPProviderSync`, `SRPProvider`) |
| proton-crypto-account | 0.20.2 (proton-crypto-account/Cargo.toml:3) | 0.20.1 (2026-10-08) | MIT | user/address key unlock, salts, recipient prefs; re-exports proton-crypto (proton-crypto-account/src/lib.rs:19) |
| proton-srp | 0.9.0 (proton-srp/Cargo.toml:3) | 0.8.4 (2026-10-08) | MIT | pure-Rust SRP + bcrypt mailbox hash |
| proton-rpgp | 0.10.0 (proton-rpgp/Cargo.toml:3) | 0.9.0 (2026-10-08) | MIT | pure-Rust OpenPGP on rpgp `pgp` 0.21 (proton-rpgp/Cargo.toml:10) |
| proton-crypto-subtle | 0.2.1 (proton-crypto-subtle/Cargo.toml:3) | 0.2.1 (2026-04-12) | MIT | AEAD/HKDF primitives — **not needed** by us (not a dep of proton-crypto/-account) |
| gopenpgp-sys | 0.3.10 | 0.3.9 | MIT | Go/cgo bindings — **must avoid** |
| proton-device-verification | 0.1.1 | — (not checked) | MIT | not needed |

- Licence: every crate declares `license = "MIT"` plus `license-file` (e.g. proton-crypto/Cargo.toml:5-6); root LICENSE is MIT © 2025 Proton AG. crates.io shows the licence field as "non-standard" because both keys are set.
- Workspace deps point at a private Proton registry: `registry = "proton"` (Cargo.toml workspace.dependencies) with `.cargo/config.toml` → `sparse+https://rust-registry.proton.me/index/`. Nevertheless all crates **are published on crates.io** (verified via `https://crates.io/api/v1/crates/<name>`), lagging the git head by one minor (e.g. proton-crypto 0.14.1 vs 0.15.0). crates.io metadata has the same feature set (`default=["gopgp"]`, `rustpgp=["dep:proton-rpgp"]`, `multi_be`, `facet`, `jiff`).
- What we need: **proton-crypto-account** (pulls proton-crypto, proton-srp, proton-rpgp transitively with `rustpgp`). proton-crypto-subtle: no. proton-srp/proton-rpgp: only transitively (direct use optional).

## 2. Backend selection / pure-Rust build

- proton-crypto features (proton-crypto/Cargo.toml:31-38): `default = ["gopgp"]`, `rustpgp = ["dep:proton-rpgp"]`, `gopgp = ["dep:gopenpgp-sys"]`, `multi_be = ["rustpgp","gopgp"]`.
- proton-crypto-account (proton-crypto-account/Cargo.toml:28-36): `default = ["gopgp"]`; `rustpgp = ["proton-crypto/rustpgp"]`; it depends on `proton-crypto` with `default-features = false` (line 14), so its own default is what drags in Go.
- Escape hatch to watch: `[target.'cfg(forcego)'.dependencies] gopenpgp-sys` (proton-crypto/Cargo.toml:25-26); only activated by `RUSTFLAGS=--cfg forcego`. Do not set it.
- Code selection: `#[cfg(any(feature = "gopgp", forcego))] mod go;` (proton-crypto/src/lib.rs:10-11); `rust::pgp` only under `cfg(all(feature="rustpgp", not(forcego)))` (proton-crypto/src/rust/mod.rs:1-2). `new_pgp_provider()` returns `RustPGPProvider` when `rustpgp` is on (lib.rs:218-230); enabling both without `multi_be` is a `compile_error!` (lib.rs:219-220); neither is a `compile_error!` (lib.rs:228-229). Convenience: `ProtonPGP::new_sync()` / `new_async()` (lib.rs:146-154), `ProtonPGP::new_rust_sync()` (lib.rs:196-199), `ProtonSRP::new_sync()` / `new_srp_provider()` (lib.rs:137-141, 269-271).
- README states it explicitly: "The default proton-crypto backend is GopenPGP (gopgp), which requires Go … For a pure Rust build, use: `cargo build --no-default-features -p proton-crypto -p proton-crypto-account --features rustpgp`" (README.md:22-26).

Recommended downstream config:
```toml
proton-crypto-account = { version = "0.20", default-features = false, features = ["rustpgp"] }
# if depending on proton-crypto directly too, also default-features = false:
proton-crypto = { version = "0.14", default-features = false, features = ["rustpgp"] }
```
(Every crate in the graph that depends on proton-crypto/-account must disable defaults, or cargo feature unification will re-enable `gopgp`.)

Verification (scratch copy at scratchpad/build/pcr):
- `cargo tree -p proton-crypto-account --no-default-features --features rustpgp -e normal,build` → 544 lines, **no gopenpgp-sys, bindgen, cc, openssl, ring, aws-lc, or any `-sys` crate**; `-i gopenpgp-sys` → "nothing to print". With default features, `-i gopenpgp-sys` shows gopenpgp-sys → proton-crypto → proton-crypto-account (and bindgen is downloaded). gopenpgp-sys/build.rs:137 invokes `go build` (`Command::new(env GO or "go")`).
- `cargo build -p proton-crypto -p proton-crypto-account -p proton-srp --no-default-features --features proton-crypto-account/rustpgp` → **success, 1m00s debug build, rc=0**, with no `go` installed. Only warnings were the license/license-file manifest warnings.
- `cargo test -p proton-crypto -p proton-crypto-account --no-default-features --features proton-crypto-account/rustpgp` → **all pass** (93 tests, 0 failed), including proton-crypto/tests/crypto.rs (34 tests: session-key encrypt/decrypt, `encrypt_stream_split`, `encrypt_session_key`/`decrypt_session_key`, detached/inline sign+verify), tests/srp.rs (2), and proton-crypto-account tests/keys.rs (10: user/address key unlock), recipient.rs, skl.rs, etc. These tests use the backend-agnostic `new_pgp_provider()`, so they ran against `RustPGPProvider`.
- crates.io-published proton-crypto 0.14.1 deps: proton-srp `default_features=false`, proton-rpgp/gopenpgp-sys optional, gopenpgp-sys again only under `cfg(forcego)` — same shape as git.

## 3. Rust backend coverage (`RustPGPProvider`, proton-crypto/src/rust/pgp.rs:80-395)

API traits: `PGPProviderSync` (proton-crypto/src/crypto/mod.rs:116-295), Encryptor (crypto/encrypt.rs:55-290), Decryptor (crypto/decrypt.rs:13-180), Signer (crypto/sign.rs:17-100), Verifier (crypto/verify.rs:87-180), `ArmorerSync` (crypto/armor.rs:2-16).

| need | API | rust impl |
|---|---|---|
| decrypt message w/ address keys | `new_decryptor().with_decryption_key_refs(..).with_verification_keys(..).decrypt(data, DataEncoding::Armor)` (decrypt.rs:36-51,155) | rust/pgp/decrypt.rs:160-169 → proton_rpgp |
| verify | `VerifiedData::verification_result()` / `new_verifier().verify_detached/verify_inline/verify_cleartext` (verify.rs:54,140-165) | rust/pgp/verify.rs |
| encrypt to many recipients | `new_encryptor().with_encryption_keys(iter)` / `with_encryption_key_refs` (encrypt.rs:94-110), `.encrypt()` / `encrypt_raw()` | rust/pgp/encrypt.rs:318-340,406-421 |
| sign detached / inline / cleartext | `new_signer().with_signing_key(..).sign_detached / sign_inline / sign_cleartext` (sign.rs:70-86) | rust/pgp/sign.rs |
| session keys (send packages) | `session_key_generate(SessionKeyAlgorithm)`, `session_key_import/export` (mod.rs:168-185); `Encryptor::with_session_key[_ref]` (encrypt.rs:136-143), `EncryptorSync::encrypt_session_key(&sk) -> PGPKeyPackets` (encrypt.rs:211), `generate_session_key` (encrypt.rs:190) | rust/pgp.rs:124-157; rust/pgp/encrypt.rs:402-427 |
| split messages / attachments | `PGPMessage::as_key_packets()/as_data_packet()` (encrypt.rs:18-21), `pgp_message_import` (mod.rs:272), `encrypt_stream_split` (encrypt.rs:236), `DecryptorSync::decrypt_session_key(key_packets)` (decrypt.rs:166) then `with_session_key(sk).decrypt(data_packet, Bytes)` | rust/pgp/encrypt.rs:442-472; decrypt.rs:171-175 |
| armor/dearmor | `armorer().armor_message/armor_signature/armor_public_key/armor_private_key/unarmor` (armor.rs:4-16); `PGPMessage::armor()` | rust/pgp/armor.rs |
| import passphrase-locked armored key | `private_key_import(key, passphrase, DataEncoding::Armor)` (mod.rs:209-214) — import+unlock in one step | rust/pgp.rs:175-183 |
| public key import/export | `public_key_import/export` (mod.rs:190-205) | rust/pgp.rs:159-173 |

Gaps / caveats found by grep (`unimplemented!|todo!|NotSupported|not supported`) in proton-crypto/src/rust and proton-rpgp/src:
- **No `todo!()`/`unimplemented!()`** anywhere in the rust backend or proton-rpgp non-test code. Every trait method is implemented.
- `EncryptionError::NotSupported("V5 session key is not supported for encryption")` (proton-rpgp/src/key.rs:730-731) and "missing aead algorithm for v6 session key" (key.rs:720-722) — edge cases, irrelevant for Proton mail (v4 keys, SEIPDv1).
- `session_key_import` with `SessionKeyAlgorithm::Unknown` creates a SEIPDv2 key (rust/pgp.rs:144); invalid algorithm → `CryptoInfoError("invalid session key algorithm")` (rust/pgp/keys.rs:44).
- **Encryption "streaming" is buffered in memory**: comments "No streaming support yet, buffering data in memory." (rust/pgp/encrypt.rs:434,446,456; writer doc at :73,:155) and the streaming verifier also buffers (rust/pgp/verify.rs:105). Decryption streaming is real (proton-rpgp/src/decrypt.rs:279-293, `Seipdv1ReadMode::Streaming`). Matters only for very large attachments.
- proton-rpgp README tracked advisories: RUSTSEC-2023-0071 (RSA timing, Marvin), RUSTSEC-2025-0144 and GHSA-5x2r-hc65-25f9 (ml-dsa) (proton-rpgp/README.md:23-29).
- `mailbox_password` requires the password be valid UTF-8 (`std::str::from_utf8`, rust/srp.rs:149); Go takes raw bytes.

## 4. proton-crypto-account: unlocking keys

Passphrase derivation (Rust, pure, bcrypt):
- `Salts` (Vec<`Salt{ID, KeySalt}`>, deserialises /core/v4/keys/salts) — proton-crypto-account/src/salts.rs:32-39,118.
- `Salts::salt_for_key(&srp_provider, &KeyId, key_pass) -> KeySecret` (salts.rs:132-145) → `KeySalt::salted_key_passphrase` (salts.rs:104-112) → `SRPProvider::mailbox_password(password, salt16)` (proton-crypto/src/srp.rs:107-111; impl proton-crypto/src/rust/srp.rs:144-153) → `proton_srp::mailbox_password_hash` (proton-srp/src/pmhash.rs:131-140, bcrypt crate). The secret is `HashedPassword::password_hash()` = the 31-char bcrypt hash suffix (proton-crypto/src/srp.rs:52-57; salts.rs:110-111).
- Go equivalent: `Salts.SaltForKey` (GPA salt_types.go:17-37) → `srp.MailboxPassword(keyPass, keySalt)` then `saltedKeyPass[len-31:]` (salt_types.go:31,36). Same algorithm. (Note Go returns `nil, nil` on hash error, salt_types.go:32-33 — a Go bug, not a semantic difference.)

User keys:
- `UserKeys(Vec<LockedKey>)::unlock(&provider, &KeySecret) -> UnlockResult<UnlockedUserKey>` (proton-crypto-account/src/keys/user_keys.rs:199-241): `private_key_import(armored, salted_password, Armor)` + `private_key_to_public_key`; failures collected in `UnlockResult.failed`, not fatal. Async variant at :247. Does **not** filter on `active`; Go filters `Active` (GPA keyring.go:152) and checks `uk.Check()` (keyring.go:235-240).
- `LockedKey` fields `ID, Version, PrivateKey, Token, Signature, Activation, Primary, Active, Flags, RecoverySecret…, AddressForwardingID` (keys/api_keys.rs:141-176) — directly deserialisable from API JSON.

Address keys (token + signature, "new" format):
- `AddressKeys::unlock(&provider, user_keys, passphrase: Option<&KeySecret>)` (keys/address_keys.rs:312-366). If `Token` and `Signature` present → `crypto::import_key_with_token` (crypto/key_import.rs:51-69) → `decrypt_key_token` (key_import.rs:20-45): decrypt armored token with user private keys **and** verify detached `Signature` (`DetachedSignatureVariant::Plaintext`) with user public keys; verification failure is an error (`verified_data.verification_result()?`, :43). Then the decrypted token is the passphrase for `private_key_import` (key_import.rs:72-85).
- Missing Token/Signature → legacy path `unlock_legacy_key` (key_import.rs:158-180) using the salted mailbox `KeySecret` (pass `Some(&key_secret)`). Missing `Flags` → `KeyError::MissingValue` (address_keys.rs:322-325).
- Go equivalent: `Key.Unlock` (GPA keyring.go:180-194) → `getPassphraseFromToken` (keyring.go:196-221: `kr.Decrypt(token)` + `kr.VerifyDetached(token, sig)`), legacy falls back to passphrase (keyring.go:183-184); orchestration `Unlock(user, addresses, saltedKeyPass)` (GPA unlock.go:12-41). Rust provides the equivalent pieces; we write the orchestration (`UnlockedAddressKeys::primary_for_mail` / `AddressKeySelector` help, address_keys.rs:146,446-512).
- Also present and useful for sending: `keys/recipient.rs` (`EncryptionPreferences`, `RecipientPublicKeyModel`, `CryptoMailSettings`, :147-724) — Proton's send-preference logic.

## 5. proton-srp / SRP login

- High-level: `SRPProvider::generate_client_proof(username, password, version: u8, salt, modulus, server_ephemeral) -> ClientProof{proof, ephemeral, expected_server_proof}` (all base64 strings) (proton-crypto/src/srp.rs:6-14,84-92); `ClientProof::compare_server_proof(&str)` constant-time (srp.rs:18-23). Implementation `RustSRP` (proton-crypto/src/rust/srp.rs:120-142) → `proton_srp::SRPAuth::new(..)?.generate_proofs()`.
- Low-level (proton-srp directly): `SRPAuth::new(&impl ModulusSignatureVerifier, Option<&str> username, password, SrpHashVersion, salt_b64, signed_modulus, server_ephemeral_b64)` (proton-srp/src/srp/client.rs:137-157), `SRPAuth::with_pgp(..)` (needs feature `pgpinternal`, :176-196), `generate_proofs() -> SRPProof` (:200), `SRPProofB64` (:37-58). Versions 0-4 (`SrpHashVersion`, proton-srp/src/lib.rs:22-46); username only used for v0-v2 (lib.rs:55-66).
- **Modulus signature is verified**: `new_with_modulus_verifier` calls `verifier.verify_and_extract_modulus(modulus, include_str!("../../resources/server_public_key.asc"))` (client.rs:303-316) — Proton's modulus key is embedded (proton-srp/resources/server_public_key.asc, Ed25519 key). Via proton-crypto the verifier is `SRPModulusVerifer` using the selected PGP backend's `verify_cleartext` and `verification_result()` (proton-crypto/src/rust/srp.rs:25-47); stand-alone proton-srp uses `RPGPVerifier` (pgp_modulus.rs:51-78). Modulus length must be 256 bytes, salt 10 bytes (client.rs:318-330; core.rs:61-64).
- Go comparison: `NewClientWithLoginWithHVToken` (GPA manager_auth.go:35-73): POST /auth/v4/info (:75-85) → `srp.NewAuth(info.Version, username, password, info.Salt, info.Modulus, info.ServerEphemeral)` (:41) → `GenerateProofs(2048)` (:46) → POST /auth/v4 with `Username, ClientProof, ClientEphemeral, SRPSession` (:51-56, `AuthReq` manager_auth_types.go:36-43) → compare `ServerProof` (:61-70, only if `m.verifyProofs`).
- Go-side steps **not** covered by the Rust crates (we must implement over HTTP): /auth/v4/info + /auth/v4 requests and passing `SRPSession`; human-verification headers (`addHVToRequest`, manager_auth.go:101); 2FA `POST /auth/v4/2fa` (GPA auth.go:9-13; `TwoFA` info manager_auth_types.go:13,54) incl. TOTP/FIDO2; `PasswordMode` one/two-password (manager_auth_types.go:55,82-87 — in two-password mode the *mailbox* password, not the login password, feeds the key salt); token refresh (manager_auth.go:109+); GET /core/v4/keys/salts (GPA salt.go:9); /auth/v4/modulus for verifier generation (not needed for login).

## 6. Warnings, MSRV, static linking

- README: "Utility crates for cryptographic operations at Proton. Not intended or vetted for general usage outside Proton." (README.md:3-4); "We are not currently accepting external contributions … open-source mirror is provided for transparency and reference." (README.md:30). No per-crate READMEs except proton-rpgp.
- MSRV: **not declared** (no `rust-version` in any Cargo.toml; no rust-toolchain file). Edition 2021. Effective MSRV is set by deps; highest seen among checked deps' `rust-version` = 1.89 (in the 0.21 pgp / ml-kem / crypto-bigint 0.7 / jiff set — exact attribution not pinned down). Built fine on 1.96.
- Static linking: pure-Rust graph contains no openssl, ring, aws-lc, bindgen, cc or `*-sys` crates (cargo tree above). Optional `rusqlite` behind `sql` feature of proton-crypto-account (Cargo.toml:22,30) — leave off. RNG via `rand`/`getrandom` (OS syscall). So a musl static build should be feasible (not tested here).
- Clock: `crypto_clock().set_provider(..)` (proton-crypto/src/lib.rs:83-118) — the crate recommends using server time for crypto operations.
