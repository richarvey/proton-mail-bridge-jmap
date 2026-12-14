# 02 — Proton API endpoints (go-proton-api) and the fake server

Sources: go-proton-api @ 5efde1c (2026-12-11), path `GPA=go-proton-api`.
proton-bridge @ 36d7b6a (pins go-proton-api v0.4.1-0.20260901104215-8a62023d3e38), path `BR=.../refs/proton-bridge`.
All file:line refs are relative to GPA unless prefixed BR/.
"Bridge uses" = a non-test call site found under BR/internal.

---------------------------------------------------------------------
## Part A — Endpoints

### Cross-cutting: headers, retries, errors

- Base URL: `DefaultHostURL = "https://mail.proton.me/api"` (manager_builder.go:13).
- `x-pm-appversion`: set on every request by an OnBeforeRequest hook (manager_builder.go:75-78). Default `"go-proton-api"` (manager_builder.go:17), which the comment says must be changed for production use. Override with `WithAppVersion` (option.go:29).
  - Bridge format: `fmt.Sprintf("%v-%v@%v", getAPIOS(), AppName, version)` → **`linux-bridge@3.x.y`** (BR/internal/constants/version_default.go:25-27; `AppName="bridge"` at BR/internal/constants/constants.go:59; getAPIOS gives linux/macos/windows at constants.go:75-90). Passed in at BR/internal/bridge/api.go:40.
  - So the expected shape is `<os>-<app>@<semver>`. Our own string (say `linux-<ourapp>@x.y.z`) may be refused by the real API with 5003 if Proton does not know the app name. The source can't settle that. Treat it as a risk to test early.
- `x-pm-uid: <UID>` and `Authorization: Bearer <AccessToken>` are set per request in client.go:163-169 (`SetAuthToken`).
- HV retry headers: `x-pm-human-verification-token` (manager_auth.go:140) and `x-pm-human-verification-token-type` (manager_auth.go:141). The type value is the methods joined with commas (hv.go:17-23).
- Error envelope `APIError{Status, Code, Error(msg), Details}`: response.go:37-51. Codes (response.go:20-32):
  1000 Success, 1001 Multi, 2001 InvalidValue, **5001 AppVersionMissing**, **5003 AppVersionBad**, 6003 UsernameInvalid, 8002 PasswordWrong, **9001 HumanVerificationRequired**, 10004 PaidPlanRequired, 10013 AuthRefreshTokenInvalid, 12087 HumanValidationInvalidToken. **5005 not found** in either repo. Bridge registers a handler for 5003 (`AddErrorHandler(proton.AppVersionBadCode…)` BR/internal/bridge/bridge.go:390; manager.go:52).
- Human verification: 9001 with `Details: {HumanVerificationMethods:[...], HumanVerificationToken:"..."}` (hv.go:11-15; parsed by `GetHVDetails` at hv.go:27). The HTTP status in the test fixture is 422 (response_test.go:104-115). Bridge builds the web URL `https://verify.proton.me/?methods=<m1,m2>&token=<token>` (BR/internal/hv/hv_default.go:28-32). After solving it, retry login with `NewClientWithLoginWithHVToken` (manager_auth.go:35), which adds the HV headers to POST /auth/v4. `GetUserWithHV` (user.go:15) does the same for GET /users.
- Retry (resty) in manager_builder.go:87-93: `SetRetryCount(3 default)`, `SetRetryMaxWaitTime(1m)`, and retry conditions `catchTooManyRequests` (**429 or 503**), `catchDialError`, `catchDropError`. `catchRetryAfter` (response.go:146-170) parses `Retry-After` in **integer seconds** (fallback 10s) and adds 0-9s random jitter. Other statuses use resty's default exponential backoff.
- 401 handling: `Client.doRes` (client.go:123-155) refreshes once on 401 and replays the request. `authRefresh` (client.go:174-215) treats 400/422 from refresh as de-auth (runs deauth handlers). 409/429/500/503 from refresh count as transient.
- A `Date` response header is used to set the gopenpgp clock (`updateTime` response.go:136-143).

### Phase 1 — auth / user / keys

| Op | Method + path | Req / Res types | Bridge uses |
|---|---|---|---|
| Auth info (SRP challenge) | POST /auth/v4/info | `AuthInfoReq{Username}` → `AuthInfo{Version,Modulus,ServerEphemeral,Salt,SRPSession,2FA TwoFAInfo}` (manager_auth_types.go:3-14); call manager_auth.go:75 | yes (inside login) |
| Modulus | GET /auth/v4/modulus | `AuthModulus` (manager_auth_types.go:23) manager_auth.go:87 | no |
| Login | POST /auth/v4 | `AuthReq{Auth2FAReq embedded, Username, ClientEphemeral, ClientProof, SRPSession}` (manager_auth_types.go:36-43) → `Auth{UserID,UID,AccessToken,RefreshToken,ServerProof,Scope,2FA,PasswordMode}` (:45-56). Flow manager_auth.go:35-72: SRP via `go-srp` `srp.NewAuth(info.Version, user, pass, salt, modulus, serverEphemeral)`, `GenerateProofs(2048)`, base64 proofs; ServerProof is verified against ExpectedServerProof | yes: BR/internal/bridge/user.go |
| 2FA | POST /auth/v4/2fa | `Auth2FAReq{TwoFactorCode string omitempty; FIDO2 FIDO2Req}` (manager_auth_types.go:96-99; FIDO2Req :29-35) auth.go:9 | yes: TOTP (BR/internal/bridge/user.go:230, cli/accounts.go:285) and FIDO2 (BR/internal/fido/utils.go:106) |
| 2FA status | `Auth.TwoFA.Enabled` bitmask: 1=TOTP, 2=FIDO2, 3=both (manager_auth_types.go:76-88). FIDO2 info = `{AuthenticationOptions any, RegisteredKeys[]}` | | |
| Refresh | POST /auth/v4/refresh | `AuthRefreshReq{UID,RefreshToken,ResponseType:"token",GrantType:"refresh_token",RedirectURI:"https://protonmail.ch",State:random32,AccessToken omitempty}` (manager_auth_types.go:101-109; built at manager_auth.go:109-137) → `Auth` | yes (NewClientWithRefresh manager_auth.go:20) |
| Logout | DELETE /auth/v4 | auth.go:15 | yes |
| Sessions | GET/DELETE /auth/v4/sessions[/uid] | `AuthSession` (manager_auth_types.go:111) auth.go:21-45 | — |
| User | GET /core/v4/users | `{User}` → `User{ID,Name,DisplayName,Email,Keys,UsedSpace,MaxSpace,MaxUpload,...}` (user_types.go:3-18) user.go:11-27 | yes (heavily) |
| Addresses | GET /core/v4/addresses, GET /core/v4/addresses/{id} | `{Addresses}` → `Address{ID,Email,Send,Receive,Status,Type,Order,DisplayName,Keys}` (address_types.go:3-16; Status 0 disabled/1 enabled/2 deleting :22-28; Type 1 original…5 external :30-38) address.go:12,30 | yes |
| Key salts | GET /core/v4/keys/salts | `{KeySalts []Salt{ID,KeySalt}}` (salt_types.go:11-15) salt.go:9 | yes BR/internal/bridge/user.go:391 |

**Unlock** (mailbox password to keyrings):
1. `salts.SaltForKey(password, user.Keys.Primary().ID)` (salt_types.go:17-37): base64-decode KeySalt, `srp.MailboxPassword(pass, salt)` (bcrypt), take the **last 31 bytes**. That gives `saltedKeyPass`. Bridge: BR/internal/bridge/user.go:391-396.
2. `proton.Unlock(user, addresses, saltedKeyPass, ph)` (unlock.go:12-41). User keys unlock directly with saltedKeyPass (keyring.go:146). Each address key is tried with `TryUnlock`. If `Key.Token` and `Key.Signature` are set, the token is decrypted with the user keyring and its detached signature is verified, and the token becomes the key passphrase (keyring.go:180-221). Otherwise saltedKeyPass is used (legacy). Bridge does the same through `apiUser.Keys.Unlock` / `apiAddr.Keys.Unlock` (BR/internal/usertypes/keys.go:29-54).
- `Key{ID,PrivateKey(armored),Token,Signature,Primary,Active,Flags}` keyring.go:59-67.
- Two-password mode: `Auth.PasswordMode` 1 = one password, 2 = two passwords (manager_auth_types.go:90-94). In mode 2 the mailbox password (not the login password) goes into step 1.

### Phase 2 — read

| Op | Method + path | Types / notes | Bridge uses |
|---|---|---|---|
| Labels | GET /core/v4/labels?Type=N (one call per type) | `{Labels []Label}`; `Label{ID,ParentID,Name,Path(“/”-joined string on wire → []string),Color,Type}` (label_types.go:23-30, custom JSON :32-66). `LabelType`: 1 Label, 2 ContactGroup, 3 Folder, 4 System (:83-90). label.go:28 | yes |
| System label IDs | label_types.go:8-21 | 0 Inbox, 1 AllDrafts, 2 AllSent, 3 Trash, 4 Spam, 5 AllMail, 6 Archive, 7 Sent, 8 Drafts, 9 Outbox, **10 Starred**, 12 AllScheduled | |
| Create/update/delete label | POST /core/v4/labels, PUT /core/v4/labels/{id}, DELETE /core/v4/labels/{id} | `CreateLabelReq{Name,Color,Type,ParentID}` (label_types.go:68), `UpdateLabelReq{Name,Color,ParentID}` (:76). label.go:49-80 | yes |
| Message metadata list | **POST /mail/v4/messages with header `X-HTTP-Method-Override: GET`**, JSON body `{MessageFilter..., Page, PageSize, Sort:"ID"}` → `{Messages []MessageMetadata, Total, Stale}`. The client loops while `Stale` is true. message.go:294-329 | `MessageFilter{ID[],Subject,AddressID,ExternalID,LabelID,EndID,Desc}` (message_types.go:50-58). **Page size max = 150** (`maxPageSize` paging.go:13). Count = the same call with `Limit:0` (string), reading `Total` (message.go:270-292). `GetMessageMetadata` fetches all pages in parallel (message.go:59-67) | yes. Bridge sync pages with `Desc:true` and `EndID` cursor, **page size 128** (BR/internal/services/syncservice/stage_metadata.go:61, 165-195). IMAP connector uses 150 (BR/internal/services/imapservice/connector.go:430) |
| Message IDs | GET /mail/v4/messages/ids?AfterID=&Limit= → `{IDs}` | max 1000 (`maxMessageIDs` message.go:16). `GetAllMessageIDs` loops with AfterID (message.go:70-85, 248-268) | yes (BR/internal/user/debug.go:150 and the imap connector API) |
| Message fetch | GET /mail/v4/messages/{id} → `{Message}` | `Message{MessageMetadata, Header, ParsedHeaders, Body(armored PGP), MIMEType, Attachments}` (message_types.go:61-68). Decrypt with the address keyring (:155-166). `GetFullMessage` also downloads attachments (message.go:18-39) | yes |
| MessageMetadata | message_types.go:14-35 | ID, AddressID, LabelIDs, ExternalID, Subject, Sender, To/CC/BCC/ReplyTos (*mail.Address), Flags, Time (unix), Size, Unread, **IsReplied, IsRepliedAll, IsForwarded**, NumAttachments. `Starred()` = LabelIDs contains "10" (:41-43). `IsDraft()` = no Received/Sent flag (:45-47). `MessageFlag` bits incl. Replied 1<<5, RepliedAll 1<<6, Forwarded 1<<7 (:71-107) | |
| Counts | GET /mail/v4/messages/count → `{Counts []MessageGroupCount{LabelID,Total,Unread}}` | message.go:331; message_types.go:218 | yes (syncservice/handler.go:197) |
| Conversations | **not found**. go-proton-api has no conversation endpoints or types | | no |
| Attachment download | GET /mail/v4/attachments/{id}. Raw body = **encrypted data packet only**. Decrypt with `Attachment.KeyPackets` (base64) + the address keyring | attachment.go:13-23, 82-100; `Attachment{ID,Name,Size,MIMEType,Disposition,Headers,KeyPackets,Signature}` attachment_types.go:7-18 | yes |
| Events latest | GET /core/v4/events/latest → `{EventID}` | event.go:11-23 | yes (userevents/service.go:182) |
| Events since | GET /core/v4/events/{id} → `Event` + `More` (Bool) | event.go:104-118. `GetEvent` follows `More` up to 50 pages (`maxCollectedEvents` event.go:27-56). `Event{EventID, Refresh RefreshFlag, User*, UserSettings*, MailSettings*, Messages[]MessageEvent, Labels[]LabelEvent, Addresses[]AddressEvent, Notifications, UsedSpace*}` (event_types.go:10-30). `RefreshMail=1`, `RefreshAll=255` (:77-89). `EventAction`: 0 Delete, 1 Create, 2 Update, 3 UpdateFlags (:91-98). `MessageEvent{ID,Action,Message MessageMetadata}` (:105-109); Label/Address events have the same shape (:111-121) | yes (userevents/service.go:271) |
| Mail settings | GET /mail/v4/settings → `MailSettings{DisplayName,Signature,DraftMIMEType,AttachPublicKey,Sign,PGPScheme}` | mail_settings.go:9; mail_settings_types.go:5-12 | yes (smtp.go:116) |

### Phase 3 — writes

All bulk calls chunk IDs at **150** (`maxPageSize`) on the client.
| Op | Method + path | Body / notes | Bridge |
|---|---|---|---|
| Mark read | PUT /mail/v4/messages/read | `MessageActionReq{IDs}` (message_types.go:189) message.go:99 | yes |
| Mark unread | PUT /mail/v4/messages/unread | message.go:167 | yes |
| Mark forwarded / unforwarded | PUT /mail/v4/messages/forward, /unforward → `{Code, Responses[{ID,Response}]}` | message.go:111-165 | yes (IMAP $Forwarded, connector.go:724) |
| Answered flag | **no explicit set endpoint found**. IsReplied/IsRepliedAll are set server-side when a draft created with `ParentID` + `Action` (Reply/ReplyAll/Forward) is sent | | |
| Label / unlabel (also star=label "10", move to folder, move to trash = label "3", archive = "6") | PUT /mail/v4/messages/label, /unlabel | `LabelMessagesReq{LabelID, IDs}` → `LabelMessagesRes{Responses[{ID,Response APIError}], UndoToken}` (message_types.go:193-216). On partial failure the client calls POST /mail/v4/undoactions with the collected tokens (message.go:181-246; undo.go:12-21) | yes |
| Delete (permanent) | PUT /mail/v4/messages/delete | `MessageActionReq`; chunks sent in parallel (message.go:87-97) | yes |
| Draft create | POST /mail/v4/messages (no override header) | `CreateDraftReq{Message DraftTemplate, AttachmentKeyPackets[], ParentID, Action}` (message_draft_types.go:32-38); `DraftTemplate{Subject,Sender,To/CC/BCC,Body,MIMEType,Unread,ExternalID}` (:9-20); `CreateDraftAction` 0 Reply, 1 ReplyAll, 2 Forward, 3 AutoResponse, 4 ReadReceipt (:22-30). The client encrypts Body with the address key before posting (message_send.go:11-40) | yes |
| Draft update | PUT /mail/v4/messages/{id} | `UpdateDraftReq{Message, AttachmentKeyPackets}` (message_draft_types.go:40) message_send.go:42-73 | not called by bridge |
| Import (APPEND) | POST /mail/v4/messages/import (multipart) | `ImportReq{Metadata{AddressID,LabelIDs,Unread,Flags},Message}` (message_import_types.go:10-36). Max 10 messages and 50 MB per request (message_import.go:20-30) | yes |
| Empty folder | **not found** (no `/messages/empty` in client or fake server) | | |

### Phase 4 — send

| Op | Method + path | Types | Bridge |
|---|---|---|---|
| Public keys | GET /core/v4/keys?Email=addr → `{Keys []PublicKey{Flags,PublicKey(armored)}, RecipientType}`; `RecipientType` 1 Internal, 2 External (contact_types.go:14-19) | keys.go:9-22; keys_types.go:9-14. **`/core/v4/keys/all` not found** | yes (smtp.go:548) |
| Attachment upload | POST /mail/v4/attachments (multipart): form fields MessageID, Filename, MIMEType, Disposition, ContentID; file parts `KeyPackets`, `DataPacket`, `Signature` (binary detached sig of plaintext). Encrypted with the address key (attachment.go:25-80). `CreateAttachmentReq` attachment_types.go:27-36 | → `{Attachment}` | yes |
| Send | POST /mail/v4/messages/{draftID} with `SendDraftReq{Packages []*MessagePackage}` → `{Sent Message}` | message_send.go:75-87 | yes |

Package shapes (message_send_types.go):
- `EncryptionScheme` (:11-20), bit flags: 1 Internal, 2 EncryptedOutside, 4 Clear, 8 PGPInline, 16 PGPMIME, 32 ClearMIME.
- `SignatureType` (:22-28): 0 None, 1 Detached, 2 Attached.
- `MessageRecipient{Type, Signature, BodyKeyPacket(b64), AttachmentKeyPackets map[attID]b64}` (:30-36).
- `MessagePackage{Addresses map[email]*MessageRecipient, MIMEType, Type (OR of recipient schemes), Body(b64 encrypted data packet), BodyKey *SessionKey (for clear recipients), AttachmentKeys map[attID]*SessionKey}` (:38-46). `SessionKey{Key b64, Algorithm}` (:58-61).
- `SendPreferences{Encrypt, PubKey, SignatureType, EncryptionScheme, MIMEType}` (:70-96).
- Builders: `AddMIMEPackage` (requires multipart/mixed) at :102 and `AddTextPackage` (text/plain or text/html) at :123. The detailed packing is in message_send_types.go after :140 and in message_build.go / message_encrypt.go. MIME types come from gluon `rfc822.MIMEType` (TextPlain, TextHTML, MultipartMixed).
- Bridge chooses packages in BR/internal/services/smtp/smtp_packages.go:39-60 and works out per-recipient prefs from GetPublicKeys + MailSettings in smtp.go.

### Answered / forwarded / starred
- Read-side: `IsReplied`, `IsRepliedAll`, `IsForwarded` are in MessageMetadata (message_types.go:30-32), with matching Flags bits.
- Starred = system label "10".
- Write-side: forwarded has a dedicated endpoint pair. Replied/replied-all are set only by the server, as a side effect of sending a draft with ParentID+Action. **No "mark replied" endpoint found.**

---------------------------------------------------------------------
## Part B — Fake server (`server/` package)

### 1. How it starts
- It is a library: `server.New(opts...)` (server/server.go:66). It wraps a **`net/http/httptest.Server`** with a gin router (server/server_builder.go:48-104).
- TLS: `withTLS` defaults to **true**, giving `httptest.StartTLS()` with httptest's built-in self-signed cert. **`server.WithTLS(false)` gives plain HTTP** (server_builder.go:40, 92-96, 115-128).
- Listener: defaults to `127.0.0.1:0` (random loopback port, server_builder.go:73-81). Use **`server.WithListener(l)`** (server_builder.go:252) to bind e.g. `0.0.0.0:8080`. `s.GetHostURL()` returns the URL (server.go:77).
- Other options: `WithDomain` (default `"proton.local"`), `WithRateLimit(limit, window)` / `WithRateLimitAndCustomStatusCode` (429 or custom status + Retry-After), `WithLogger`, `WithProxyOrigin`, `WithServerConfig`, `WithMessageDedup`, `WithAuthCacher` (server_builder.go:131-266). Env var `GO_PROTON_API_SERVER_LOGGER_ENABLED` turns on gin logging (:32).
- **A standalone binary exists: `server/cmd/server/main.go`.** It is a gRPC control service (urfave/cli, flags `--port` default 8080 = gRPC port, `--tls`). It calls `server.New(server.WithTLS(c.Bool("tls")))` with no listener option, so **the HTTP API binds 127.0.0.1:random port and can't be reached from outside a container**. The gRPC `GetInfo` returns HostURL. The gRPC RPCs are GetInfo, CreateUser, RevokeUser, CreateAddress, RemoveAddress, CreateLabel only (server/proto/server.proto). There is **no Dockerfile** in the repo, and no way to seed messages over gRPC. A gRPC CLI client is at server/cmd/client/.
- No-auth HTTP seeding hook: `GET /internal/quark/{user:create|user:create:address|user:create:subscription|encryption:id}?strInput=<args>` (router.go:160-162; server/backend/quark.go:11-151). Example: `user:create --name alice --password pw --create-address --gen-keys RSA2048`. It returns HTML-wrapped JSON.
- **Smallest Go main for us** (sketch):
  ```go
  l, _ := net.Listen("tcp", "0.0.0.0:8080")
  s := server.New(server.WithTLS(false), server.WithListener(l), server.WithDomain("proton.local"))
  uid, addrID, _ := s.CreateUser("alice", []byte("pw"))          // server.go:109 (user + alice@proton.local address, keys)
  s.CreateAddress(uid, "alias@proton.local", []byte("pw"), true) // server.go:150
  s.CreateLabel(uid, "Work", "", proton.LabelTypeFolder)          // server.go:190
  // messages: no exported Server.CreateMessage. Seed via a proton.Client logged in
  // against s.GetHostURL(): c.ImportMessages(...) (POST /mail/v4/messages/import),
  // or CreateDraft+SendDraft between two fake users.
  select {}
  ```
  Other test hooks: `RefreshUser(uid, RefreshMail)` (forces a Refresh event), `SetMaxUpdatesPerEvent(n)` (exercises `More`), `SetAuthLife(d)` (forces 401 then refresh), `SetMinAppVersion` (5003), `SetOffline(true)` (503 on everything), `AddStatusHook(fn)` (inject any status per request), `AddCallWatcher`, `LabelMessage/UnlabelMessage`, `AddMessageCreatedEvent`, `RevokeUser` (server.go:92-257).
  - Using `backend.GenerateKey = backend.FastGenerateKey` (as in server/init_test.go:6) speeds up key generation a lot.

### 2. Completeness (router: server/router.go:21-167)
Implemented routes:
- core/v4: GET /users; GET, GET/{id}, DELETE/{id}, PUT /{id}/enable|disable, PUT /order on addresses; GET/POST/PUT/DELETE labels; **GET /keys (public key lookup), GET /keys/salts**; **GET /events/latest, GET /events/{id}**; GET /settings (+ telemetry, crashreports PUTs); GET /domains/available; POST /reports/bug.
- mail/v4: GET /settings (+ PUT attachpublic, drafttype, sign, pgpscheme); messages GET, POST (list with override or create draft), GET /ids, GET/POST/PUT /{id}, PUT read/unread/label/unlabel/delete/forward/unforward, POST /import, GET /count; POST /attachments, GET /attachments/{id}.
- auth/v4: POST / (login), POST /info, POST /refresh, DELETE /, sessions GET/DELETE.
- contacts/v4, data/v1 stats/metrics, /feature/v2/frontend, /tests/ping, /internal/quark, /proxy/*.

How it behaves:
- **SRP: real.** It uses `go-srp` server `NewServerFromSigned(modulus, verifier, 2048)`, generates a challenge and verifies proofs (server/backend/api_auth.go:12-63). The verifier is created at user creation (backend.go:123-155).
- **2FA/TOTP: not implemented.** No /auth/v4/2fa route, and `Auth.TwoFA` is never set (backend/types.go:54-65), so Enabled=0.
- **FIDO2: not implemented.**
- **Refresh: implemented** (UID + RefreshToken must match; error → 422) (auth.go:64-80, api_auth.go:65-85).
- /auth/v4/modulus: **not routed**.
- **Human verification simulation: not found** (no 9001 anywhere in server/).
- **App version:** a missing header gives 400/5001. `SetMinAppVersion` gives 400/5003, but its parser splits the header on `_` and semver-parses the second part (router.go:170-187, 318-339), so a `linux-bridge@3.x` style string would be **rejected** once a min version is set. With no min version, any non-empty value passes.
- **Rate limiting simulation: yes.** `WithRateLimit` gives 429 + `Retry-After` seconds (router.go:226-236, rate_limit.go). `SetOffline` gives 503.
- **Events: yes.** Update log per account, merged per poll, `More` when `maxUpdatesPerEvent` is set, and `Refresh` via RefreshUser (backend/api.go GetEvent).
- **Message listing:** supports filter ID/Subject/AddressID/ExternalID/LabelID/EndID/Desc (backend/api.go GetMessages). **`Total` ignores the filter** (it counts all messages, messages.go:55). Page default 0, size 100 (messages.go:22-23). There is no server-side cap of 150.
- **Labels semantics:** moving to Inbox/Sent/Drafts/Trash/Spam/Archive removes other folder labels; "10" sets starred (backend/message.go:305-340).
- **Delete is permanent** (backend/api.go:686-716).
- **Send: partially realistic.** It marks Sent, sets Replied/RepliedAll/Forwarded on the parent per draft Action, and **delivers only to recipients with `Type == InternalScheme`** who exist as fake users. It rebuilds the PGP message from BodyKeyPacket + Body and copies attachments using AttachmentKeyPackets, putting the copy in the recipient's Inbox as unread (backend/api.go:795-905). External/Clear/PGP-MIME packages are **silently ignored**. Signatures and package consistency are **not validated** beyond base64 decoding.
- **Missing vs Part A:** 2FA/FIDO2, HV, /auth/v4/modulus, /mail/v4/undoactions (the client calls it on label failure), conversations, empty-folder, /core/v4/keys/all, the Stale paging behaviour (always false), and mail-settings PUT /display and /signature (not routed).

### 3. Keys / credentials
- Keys are real PGP keys. CreateUser generates an RSA-2048 user key locked with `MailboxPassword(password, salt)[last 31]` (backend.go:123-155; crypto.go:11-18). Each address gets an RSA key whose passphrase is a random token, encrypted and signed with the user key (Token/Signature). This is the same as production key layout, so `proton.Unlock` and the salts path are exercised end to end (backend.go:287-367).
- `GenerateKey` is a package var (crypto.go:9), so tests can swap in `FastGenerateKey` (a shared precomputed RSA-1024 key; insecure but fast; crypto_fast.go).
- Tests choose the username and password themselves, so they always know them. The address is `<username>@<domain>`. Login is real SRP over HTTP. The only way to get tokens is to log in. There is no getter for access tokens.

### 4. Licence / toolchain
- MIT. LICENSE: "The MIT License (MIT) Copyright (c) 2020 James Houlahan". There is no separate licence in server/. COPYING_NOTES.md also states MIT.
- go.mod: `go 1.26.1`, `toolchain go1.26.11`. Key deps: gin v1.12.0, go-srp v0.0.7, gopenpgp/v2 v2.11.1-proton, gluon, resty v2 **replaced by the ProtonMail/resty fork**.
