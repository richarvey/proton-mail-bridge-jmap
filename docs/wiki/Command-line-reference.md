In the Flatpak, run these as `flatpak run com.squarecows.ProtonMailBridgeJMAP <command>`, or [set up an alias](Installing#linux-flatpak).

## Commands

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

Add `--help` to any command for its details.

## Options for every command

| Option | Environment variable | Purpose |
|---|---|---|
| `--data-dir` | `PMBJ_DATA_DIR` | Where the encrypted database is kept |
| `--key-file` | `PMBJ_KEY_FILE` | File holding the 32-byte master key (raw or 64 hex characters) |
| – | `PMBJ_PASSPHRASE` | A passphrase to make the key from, instead of a key file |
| `--log` | `PMBJ_LOG` | Log level, such as `info` or `debug` |
| `--app-version` | `PMBJ_APP_VERSION` | What the bridge tells Proton it is. It must identify this project honestly |
| `--proton-api-url` | `PMBJ_PROTON_API_URL` | Proton's API address, for testing |

## Options for `serve`

| Option | Environment variable | Default |
|---|---|---|
| `--listen` | `PMBJ_LISTEN` | `127.0.0.1:8443` |
| `--tls` | `PMBJ_TLS` | `self-signed` (or `files`, `off`) |
| `--tls-cert`, `--tls-key` | `PMBJ_TLS_CERT`, `PMBJ_TLS_KEY` | For `--tls files` |
| `--tls-names` | `PMBJ_TLS_NAMES` | Extra names for the bridge's own certificate, separated by commas |
| `--public-url` | `PMBJ_PUBLIC_URL` | The address mail apps use, when behind a proxy |
| `--admin-remote` | `PMBJ_ADMIN_REMOTE` | Off. Opens the dashboard to other machines |

The desktop app also reads `PMBJ_LISTEN`, and `PMBJ_ADMIN_LISTEN` for its dashboard (`127.0.0.1:8444`).
