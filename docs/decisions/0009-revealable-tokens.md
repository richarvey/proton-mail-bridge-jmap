# ADR 0009: Client tokens can be shown again

Status: accepted · 2026-12-21

## Decision
Besides its SHA-256 hash, each new client token is stored sealed with
XChaCha20-Poly1305 under the master key's "secrets" subkey, bound to the token
id. The dashboard can show it again on request.

This amends the brief's rule that tokens are stored only as hashes. The
project owner asked for it on 2026-12-21.

## Details
- Sign-in by mail clients still compares hashes only.
- A token is sent to the browser only after a CSRF-checked `POST` from a
  signed-in admin. It is never hidden in the ordinary dashboard page.
- Revoking a token deletes the sealed copy.
- Tokens created earlier have no sealed copy and cannot be shown.

## Consequences
- Anyone with the database *and* the master key can now recover client
  tokens. They could already read all the mail and the Proton session.
- Anyone signed in to the dashboard can now read existing tokens. They could
  already create new ones, but a copied token is harder to notice.
