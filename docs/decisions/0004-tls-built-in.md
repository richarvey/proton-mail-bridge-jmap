# ADR 0004: Serve TLS from the binary (reverses "no TLS in v1")

Status: accepted · 2026-12-14 (approved in Phase 0 review)

## Context
The brief said not to build TLS termination in v1. But the definition of
done uses aerc, and aerc forces `https` for JMAP (`worker/jmap/configure.go:41`
sets `u.Scheme = "https"`). Plain HTTP on 127.0.0.1 therefore can't meet the
definition of done without a reverse proxy, which is a second moving part.

## Decision
Built-in TLS with rustls and the aws-lc-rs provider (amended in Phase 1: rustls 0.23.48 deprecated its ring provider for lacking post-quantum key exchange; aws-lc-sys 0.48 builds with `cc`, no cmake). The same provider serves outgoing TLS to Proton, with X25519MLKEM768 preferred:
- `tls = "self-signed"` (default): on first start, generate an ECDSA P-256 cert
  for `localhost`, `127.0.0.1` and any configured names (rcgen). Store it in
  the database. `cert export` prints the PEM for the client to trust (aerc:
  `SSL_CERT_FILE` or the system store).
- `tls = "files"`: operator-supplied cert and key (for example from their CA or
  tailnet).
- `tls = "off"`: plain HTTP, for use behind Caddy or another TLS proxy only.
  Logs a warning if bound to a non-loopback address.

## Consequences
Two more crates (tokio-rustls or axum-server, rcgen). The README still
documents Caddy and tailnet setups.
