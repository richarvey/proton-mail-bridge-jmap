# ADR 0004: Serve TLS from the binary (reverses "no TLS in v1")

Status: accepted · 2026-12-14 (approved in Phase 0 review)

## Context
The brief said not to build TLS termination in v1. But the definition of
done uses aerc, and aerc forces `https` for JMAP (`worker/jmap/configure.go:41`
sets `u.Scheme = "https"`). Plain HTTP on 127.0.0.1 therefore can't meet the
definition of done without a reverse proxy, which is a second moving part.

## Decision
Built-in TLS with rustls (ring provider, to avoid aws-lc-sys's cmake build):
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
