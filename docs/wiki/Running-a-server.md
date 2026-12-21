Run the bridge without the desktop app, on your own machine or a home server.

## On the command line

```sh
cargo build --release -p proton-mail-bridge-jmap     # Rust 1.100+, needs perl/make/cc
B=target/release/proton-mail-bridge-jmap

$B init                     # creates ~/.local/share/proton-mail-bridge-jmap/master.key
$B login                    # Proton username, password, 2FA code; syncs and prints a client token
$B admin-password           # optional: password for the admin web UI
$B serve                    # https://127.0.0.1:8443
$B cert export > pmbj.pem   # trust this in your client
```

Instead of a key file you can set `PMBJ_PASSPHRASE` (Argon2id-derived key) or
point `PMBJ_KEY_FILE` at a 32-byte key (raw or 64 hex characters).

## With Docker

```sh
mkdir -p secrets
head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > secrets/master.key && chmod 600 secrets/master.key
docker compose build
docker compose run --rm proton-mail-bridge-jmap login
docker compose run --rm proton-mail-bridge-jmap admin-password
docker compose up -d
docker compose run --rm proton-mail-bridge-jmap cert export > pmbj.pem
```

The example `compose.yaml` publishes port 8443 on the host's loopback only,
runs as an unprivileged user on a read-only filesystem, and keeps state in a
named volume.

## Reaching it from other devices

Don't put the port straight on the internet. Use one of these instead.

### A private network (recommended)

Put the server and your devices on [Tailscale](https://tailscale.com) or WireGuard, listen on the private address, and add its name to the certificate:

```sh
proton-mail-bridge-jmap serve --listen 100.64.0.10:8443 --tls-names bridge.example.ts.net
```

### A reverse proxy

Let the proxy handle HTTPS with a public certificate, and run the bridge behind it:

```sh
proton-mail-bridge-jmap serve --tls off --public-url https://mail.example.org
```

> [!WARNING]
> **Block `/admin` in the proxy.** The dashboard is open only to the same machine, but when the proxy runs there too, every visitor looks local, so the dashboard's sign-in page would be reachable from outside.

For example, with [Caddy](https://caddyserver.com):

```caddy
mail.example.org {
    respond /admin* 403
    reverse_proxy 127.0.0.1:8443
}
```
