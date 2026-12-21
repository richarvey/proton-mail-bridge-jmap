# fake-proton: test-only fake Proton API

This directory holds a small Docker test harness. It runs the **fake Proton API
server** from
[go-proton-api](https://github.com/ProtonMail/go-proton-api)'s `server` package
(pinned to commit `5efde1c630f53e479ef724f879ba213a895123d2`), with a JSON
**control API** on top for seeding users, addresses, labels and messages
from integration tests.

It is **for tests only**. It uses insecure precomputed keys by default and
must never be pointed at real accounts or given real credentials.

## Licence

- The wrapper code here (`*.go`, `Dockerfile`, `compose.yaml`) is
  AGPL-3.0-or-later, like the rest of this project.
- go-proton-api, including the fake server it wraps, is **MIT** licensed
  (Copyright (c) 2020 James Houlahan). It is used as a normal Go module
  dependency and is not vendored here.

## Running

Go does not need to be installed on the host. The build runs in Docker
(`golang:1.26` builder, `distroless/static` runtime).

```sh
docker compose -f tests/fake-proton/compose.yaml up -d --build
curl -s http://127.0.0.1:18081/health        # wait until this returns 200
# ... run integration tests ...
docker compose -f tests/fake-proton/compose.yaml down
```

| Port (host)        | Port (container) | What                     |
|--------------------|------------------|--------------------------|
| `127.0.0.1:18080`  | 8080             | Fake Proton API (HTTP)   |
| `127.0.0.1:18081`  | 8081             | Control API (JSON)       |

All server state is in memory. Restart the container to reset it.

### Environment variables

| Var | Default | Meaning |
|-----|---------|---------|
| `FAST_KEYS` | `1` | `1` sets `backend.GenerateKey = backend.FastGenerateKey` (one shared precomputed RSA-1024 key, so user creation is fast). Any other value generates real RSA-2048 keys, which is slow. |
| `RATE_LIMIT` | unset | `N/SECONDS`, e.g. `50/1`, passed to `server.WithRateLimit`. Requests over the limit get `429` with a `Retry-After` header. |
| `PUBLIC_API_URL` | the server's `GetHostURL()` | The URL reported by `/health`. compose sets it to `http://127.0.0.1:18080`. |
| `API_ADDR` / `CONTROL_ADDR` | `0.0.0.0:8080` / `0.0.0.0:8081` | Bind addresses inside the container. |
| `DOMAIN` | `proton.local` | Mail domain. User `alice` gets `alice@proton.local`. |
| `GO_PROTON_API_SERVER_LOGGER_ENABLED` | unset | Any value turns on the gin request log on stdout. |

## Proton API base URL

```
http://127.0.0.1:18080
```

Routes are mounted at the **root, with no `/api` prefix**. Real Proton uses
`https://mail.proton.me/api`, but here a client calls for example
`POST http://127.0.0.1:18080/auth/v4/info`. `/api/...` returns 404. The API
is plain HTTP, not TLS.

Every request needs an `x-pm-appversion` header. Without it the server
returns `400 {"Code":5001}`. While no minimum version is configured, any
non-empty value is accepted, for example our default,
`external-mail-proton_mail_bridge_jmap@0.1.0-alpha`.

Example:

```sh
curl -s -X POST http://127.0.0.1:18080/auth/v4/info \
  -H 'x-pm-appversion: external-mail-proton_mail_bridge_jmap@0.1.0-alpha' \
  -H 'Content-Type: application/json' \
  -d '{"Username":"alice"}'
# {"Version":4,"Modulus":"-----BEGIN PGP SIGNED MESSAGE-----...","ServerEphemeral":"...",
#  "Salt":"...","SRPSession":"...","2FA":{"Enabled":0,"FIDO2":{"AuthenticationOptions":null,"RegisteredKeys":null}}}
```

There is no `"Code":1000` in successful responses: the fake server leaves it
out. For an unknown username, `/auth/v4/info` returns `401` with an empty body.

## Control API (port 18081)

All bodies are JSON, and unknown fields are rejected. Errors return
`{"error": "..."}` with status 400 (bad input), 401 (login failed), 422
(backend rejected the request) or 500.

| Method & path | Body | Response |
|---|---|---|
| `GET /health` | | `{"ok":true,"api_url":"http://127.0.0.1:18080"}` |
| `POST /users` | `{"username","password"}` | `{"user_id","address_id","email"}` (`server.CreateUser`, which creates `<username>@<domain>` with keys) |
| `POST /addresses` | `{"user_id","email","password"}` | `{"address_id"}` (`server.CreateAddress`, with send allowed). `password` must be the user's password. |
| `POST /labels` | `{"user_id","name","parent_id"?,"type":"folder"\|"label"}` | `{"label_id"}`. `type` defaults to `label`. `parent_id` works only for folders. |
| `POST /import` | `{"username","password","address_id"?,"label_ids"?,"unread"?,"flags"?:"received"\|"sent","rfc822_base64"}` | `{"message_id"}` |
| `POST /refresh` | `{"user_id"}` | `{"ok":true}`. Queues a `Refresh: 1` (RefreshMail) event for the user. |
| `POST /config` | `{"min_app_version"?:string,"auth_life_secs"?:int,"max_updates_per_event"?:int,"offline"?:bool}` | `{"ok":true,"applied":{...}}` |

### `/import` details

- The fake server has no exported "create message" hook. The control service
  therefore logs in as the user with a real go-proton-api client (SRP against
  the local API), derives the key passphrase from `/core/v4/keys/salts` (as
  Bridge does), runs `proton.Unlock`, and calls `ImportMessages`
  (`POST /mail/v4/messages/import`). The message is encrypted with the
  address key, exactly as Bridge would do it.
- Each username gets one cached client. If an import fails, the service logs
  in again and retries once. This covers expired auth and addresses added
  after the first login.
- `address_id` defaults to the user's primary address (lowest `Order`).
- If `label_ids` is **absent**, it defaults to `["0"]` (Inbox). An explicit
  `[]` gives no labels, so the message is in All Mail only. Use system IDs
  (`"0"` Inbox, `"6"` Archive, `"7"` Sent, `"10"` Starred, ...) or IDs from
  `/labels`. The server rejects `"5"` (All Mail), `"1"`/`"2"` (all drafts /
  all sent), `"8"` (Outbox), and more than one folder (exclusive label).
- `flags` defaults to `received`.
- `rfc822_base64` is standard base64 of the raw message. Use CRLF line
  endings for safety.

### `/config` details

- `min_app_version` calls `SetMinAppVersion`. An empty string clears it.
  **The fake server parses `x-pm-appversion` by splitting on `_` and
  semver-parsing the second part.** Once a minimum is set, our default
  (which contains underscores) is **rejected** (`400`, `Code 5003`), but
  `app_0.1.0` is checked against the minimum. Use this to test the "app too old" path.
- `auth_life_secs` calls `SetAuthLife` (the default is 1 hour). The server
  checks token age on every request against the current value, so the
  change also applies to existing sessions. Expired tokens get a 401, which
  exercises `/auth/v4/refresh`.
- `max_updates_per_event` calls `SetMaxUpdatesPerEvent`. It makes events
  page with `More: 1`.
- `offline: true` calls `SetOffline`. Every API call then returns 503 until
  it is set back to `false`.

## Known limitations of the fake server

- **No 2FA / TOTP / FIDO2**: `2FA.Enabled` is always 0 and there is no
  `/auth/v4/2fa` route.
- **No human verification** (code 9001) and no CAPTCHA.
- **No `/auth/v4/modulus`** route.
- **No conversations**: `ConversationID` is not populated and there are no
  conversation endpoints.
- **Send delivers only Internal-scheme packages**, and only to recipients
  who are users on this fake server. External, Clear and PGP/MIME packages
  are silently dropped. Signatures and package consistency are not checked.
- Delete is permanent. There is no empty-folder and no
  `/mail/v4/undoactions`.
- The message list `Total` ignores the filter, and `Stale` is always false.
- `PUT /mail/v4/settings/display` and `/signature` are not routed.
- `POST /users` does **not** reject duplicate usernames. A second user with
  the same name is created. Use unique names per test.
- State is in memory only. Users and messages are lost when the container
  restarts.
- `FAST_KEYS=1` gives every key the same RSA-1024 key material. That is fine
  for functional tests but meaningless for any crypto assertions about key
  uniqueness.

## Patches

The Docker build applies one patch to go-proton-api's server (see `Dockerfile`):
the fake server uses a single 16-byte salt for both SRP and the key passphrase,
but the real API's SRP salt is 10 bytes and Proton's Rust SRP implementation
(`proton-srp`, `srp/client.rs:326-329`) rejects any other size. The patch uses
the first 10 bytes for SRP only (as `salt[:10:10]`, so go-srp appending its suffix cannot overwrite the key salt in place); key salts stay 16 bytes.
