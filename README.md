# proton-mail-bridge-jmap

An **unofficial**, self-hosted bridge that serves your Proton Mail over
[JMAP](https://jmap.io) (RFC 8620 / RFC 8621), so JMAP clients such as
[aerc](https://aerc-mail.org) can read, organise, search and send Proton mail
without IMAP or SMTP.

> Not affiliated with or endorsed by Proton AG. It identifies itself to
> Proton honestly (`x-pm-appversion: Other_<version>`, Proton's slot for non-Proton clients,
> with the project named in the User-Agent)
> and never impersonates an official Proton app.
>
> Because of that, Proton's security page and sign-in emails list its
> sessions as **"Unknown application"**. That is this bridge.

One static Rust binary, one encrypted SQLite file, no other services.
Multiple Proton accounts work like the official Bridge: each login gets its
own client credentials.

## Read this first: the security model

- **Proton's end-to-end encryption ends here.** This service decrypts your
  mail so it can serve it over JMAP. Anyone who holds a valid client token,
  or who controls the machine and the master key, can read that account's mail.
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
- To use it from other devices, put it behind **Tailscale/WireGuard** or a
  **TLS reverse proxy** (e.g. Caddy) rather than exposing the port directly.

## Quick start (binary)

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

## Quick start (Docker)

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

## aerc

aerc speaks JMAP over HTTPS and sends the token as a bearer token with the
`jmap+oauthbearer` scheme:

```ini
[Proton]
source        = jmap+oauthbearer://:pmbj_YOUR_TOKEN@127.0.0.1:8443/.well-known/jmap
outgoing      = jmap://
from          = Your Name <you@proton.me>
default       = Inbox
cache-state   = true
```

aerc must trust the certificate, for example `SSL_CERT_FILE=/path/to/pmbj.pem aerc`
(or add it to your system trust store, or use a reverse proxy with a public
certificate).

## Desktop app (macOS, Linux, Windows)

`proton-mail-bridge-jmap-desktop` runs the same server in the background and
puts an icon in the menu bar (macOS), notification area (Windows) or system
tray (Linux, via StatusNotifierItem; no GTK needed). Its menu shows the sync
status and opens the dashboard already signed in (a single-use link), adds a
Proton account, downloads the TLS certificate or shows the JMAP address.

```sh
cargo build --release -p proton-mail-bridge-jmap-desktop
target/release/proton-mail-bridge-jmap-desktop
```

- The database key is created on first run and kept in the OS keychain
  (macOS Keychain, Windows Credential Manager, Linux Secret Service). Without a
  keychain it falls back to a 0600 `master.key` in the data directory. An
  existing CLI key file or `PMBJ_KEY_FILE` / `PMBJ_PASSPHRASE` are honoured,
  so the CLI and the desktop app can share one database.
- JMAP is served on `https://localhost:8443` (self-signed, as for `serve`) and
  the dashboard on `http://localhost:8444/admin`, loopback only, so the
  browser shows no certificate warning. Change with `PMBJ_LISTEN` and
  `PMBJ_ADMIN_LISTEN`.
- Logs go to `desktop.log` in the data directory.
- Start at login: macOS System Settings → General → Login Items; Windows
  `shell:startup`; Linux copy `packaging/linux/*.desktop` to `~/.config/autostart/`.
- The CLI works alongside it on the same data: the desktop packages build it
  with the `keychain` feature, so it reads the key the tray app keeps in the
  keychain.

Packages (see `docs/releasing.md`): a universal, notarised macOS DMG (also as
a Homebrew cask in `richarvey/homebrew-tap`, which puts the CLI on PATH), a
Windows zip (signed through SignPath Foundation once the project is
accepted), a Linux tarball and a Flatpak, whose command is the tray app with
no arguments and the CLI with any:
`flatpak run com.squarecows.ProtonMailBridgeJMAP token list`. To set the
dashboard password in the Flatpak:

```sh
flatpak run com.squarecows.ProtonMailBridgeJMAP admin-password
```

To type `proton-mail-bridge-jmap admin-password` as in the rest of this README,
add this alias to your shell profile:

```sh
alias proton-mail-bridge-jmap='flatpak run com.squarecows.ProtonMailBridgeJMAP'
```

Build the macOS
app yourself with `packaging/macos/package.sh`, and the Flatpak with
`packaging/flatpak/build.sh`.

## The admin web UI (the GUI)

`https://127.0.0.1:8443/admin` gives the same functions as the CLI: add a Proton
account (with 2FA, mailbox password and human verification), see sync status,
create and revoke client tokens, remove accounts and download the certificate.
It is script-free HTML built to WCAG 2.2 AA, available only from the same
machine unless you pass `--admin-remote`, and protected by its own password
(`admin-password`), CSRF tokens and a strict Content-Security-Policy.

## Human verification and CAPTCHAs

If Proton asks for human verification at login, the CLI and the admin UI show
Proton's own verification link (`https://verify.proton.me/...`) and stop. You
complete it in your own browser, confirm, and the login is retried once. This
program never attempts, automates or evades a CAPTCHA.

## CLI

| Command | Purpose |
|---|---|
| `init` | Create the data directory and a master key file |
| `login [--username U] [--password-stdin] [--token-name N] [--no-sync]` | Log in to a Proton account, sync, print client credentials |
| `logout <email>` | Log out of Proton and delete the account's local data |
| `accounts` / `status` | List accounts; show sync state, last event, counts |
| `token create --account <email> --name <device> [--expires <days>]` | New client token (the dashboard can show it again) |
| `token list [--account <email>]` / `token revoke <id>` | Manage tokens |
| `cert export` | Print the self-signed certificate |
| `admin-password` | Set the admin UI password |
| `serve [--listen ADDR] [--tls self-signed\|files\|off] [--tls-cert F --tls-key F] [--tls-names N,...] [--public-url URL] [--admin-remote]` | Run the server |

Global options (also as environment variables): `--data-dir` (`PMBJ_DATA_DIR`),
`--key-file` (`PMBJ_KEY_FILE`), `--proton-api-url`, `--app-version`, `--log`.

## What maps to what

| Proton | JMAP |
|---|---|
| Account | Account (one per login, with its own tokens) |
| Addresses (aliases, custom domains) | Identities |
| Inbox, Drafts, Sent, Archive, Spam, Trash, All Mail | Mailboxes with roles `inbox`, `drafts`, `sent`, `archive`, `junk`, `trash`, `all` |
| Folders / labels | Mailboxes (folders nest and are exclusive; labels are not) |
| Conversations | Threads |
| Unread / Starred / Forwarded / Replied | `$seen` / `$flagged` / `$forwarded` / `$answered` |

Supported methods: `Core/echo`, `Mailbox/get|changes|query|set`,
`Email/get|changes|query|queryChanges|set|import|parse`, `Thread/get|changes`,
`SearchSnippet/get`, `Identity/get|changes`, `EmailSubmission/get|changes|query|set`,
blob upload/download and EventSource push.

## Limitations

- **Keywords Proton cannot store** (custom keywords, `$junk`, a client-set
  `$answered`) are kept locally and are not visible to other Proton apps.
- **Email destroy is permanent**, as RFC 8621 requires. Clients move mail to
  Trash first (aerc does).
- **Folders:** an email is always in exactly one folder. Asking for a label-only
  set keeps the current folder; the response reports the actual `mailboxIds`.
- **Search** covers subjects and addresses at once and message bodies once they
  have been fetched; a background job slowly fetches the rest under Proton's
  rate limits.
- **FIDO2-only** two-factor accounts cannot log in yet (TOTP works).
- **Sends are final**: there is no undo-send or delayed send.
- `Email/set` create accepts `textBody`/`htmlBody`/`attachments`, not arbitrary
  `bodyStructure` (upload a raw message and use `Email/import` for full control).
- Split address mode (one JMAP account per Proton address) is not supported.
- The desktop app has been run and tested on Linux only. The macOS and Windows
  builds use the same code with each platform's native tray, but have not been run yet.

## Privacy

The bridge talks to Proton's API for the accounts you add, and to nothing else:
no telemetry, no update check. Mail stays in the encrypted database on your
machine and is served only to clients that hold a token you created. Proton's
own [privacy policy](https://proton.me/legal/privacy) covers your account.

## Uninstalling

Remove each Proton account first (dashboard, or `logout <email>`), which signs
out of Proton and deletes its local mail. Quit the app and delete it, then
delete the data directory (`status` prints its path) and the
`proton-mail-bridge-jmap` entry in the OS keychain. Remove the certificate
from anywhere you chose to trust it. For the Flatpak,
`flatpak uninstall --delete-data com.squarecows.ProtonMailBridgeJMAP` removes
the app and its data. Windows steps are in
[packaging/windows/README.md](packaging/windows/README.md).

## Development

```sh
cargo test --workspace                                         # unit tests
docker compose -f tests/fake-proton/compose.yaml up -d --build  # go-proton-api's fake server
PMBJ_FAKE_PROTON_API=http://127.0.0.1:18080 \
PMBJ_FAKE_PROTON_CONTROL=http://127.0.0.1:18081 cargo test --workspace
```

Integration tests run real SRP logins, sync, JMAP read and write paths, sends
between two fake accounts and the admin UI, driven by Stalwart's `jmap-client`
and raw JSON. Architecture and decisions are in [`docs/`](docs/architecture.md).

## Licence

AGPL-3.0-or-later. Portions are derived from go-proton-api (MIT); see `NOTICE`.
