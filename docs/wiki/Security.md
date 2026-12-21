## What to know first

**Proton's end-to-end encryption ends at the bridge.** It decrypts your mail so that your mail apps can read it. Anyone who holds a token, or who controls the machine and the database key, can read that account's mail.

- **At rest:** everything (message metadata, cached bodies, the search index,
  client token hashes and your Proton session) lives in one SQLCipher
  database encrypted with a master key you supply. Proton session secrets are
  additionally sealed with XChaCha20-Poly1305. Lose the key and the database
  is unreadable; log in again and it resyncs from Proton.
- **In transit:** HTTPS is built in (TLS 1.3 with post-quantum hybrid key
  exchange). By default the server listens on `127.0.0.1` only and uses a
  self-signed certificate that you export and trust.
- **Client auth:** bearer tokens only. Each token is 256 random bits,
  checked by its SHA-256 hash, scoped to one account, revocable, and
  optionally expiring. A copy sealed with your master key lets the dashboard
  show it again. HTTP Basic is not accepted.
- **Logs** never contain message content, subjects, addresses, tokens or keys.
- **To Proton** it sends `x-pm-appversion: Other_<version>`, Proton's slot for
  non-Proton clients, and names this project in the User-Agent.
- To use it from other devices, put it behind **Tailscale/WireGuard** or a
  **TLS reverse proxy** (e.g. Caddy) rather than exposing the port directly.

## Reporting a security problem

Please don't put details of a vulnerability in a public issue. Open an [issue](https://github.com/richarvey/proton-mail-bridge-jmap/issues) that says only that you have something to report, and we'll arrange somewhere private.

## More

- [Privacy policy](https://github.com/richarvey/proton-mail-bridge-jmap/blob/main/PRIVACY.md)
- [Known risks](https://github.com/richarvey/proton-mail-bridge-jmap/blob/main/docs/risks.md) and [design decisions](https://github.com/richarvey/proton-mail-bridge-jmap/tree/main/docs/decisions)
