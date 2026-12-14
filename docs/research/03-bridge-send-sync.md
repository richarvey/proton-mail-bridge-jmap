# 03 — proton-bridge: send pipeline, sync, events, labels, accounts, GUI

Sources (shallow clones):
- PB = `proton-bridge` (commit 36d7b6a6)
- GPA = `go-proton-api`

All paths below are relative to those roots. Behaviour summaries only; no code is copied for porting.

---

## Part A — SMTP send pipeline

### A.0 Entry points
- SMTP server: go-smtp, AUTH PLAIN + a custom LOGIN SASL, `AllowInsecureAuth=true`, `MaxLineLength=64KiB` (PB `internal/services/imapsmtpserver/smtp.go:43-59`). No `MaxMessageBytes`/`MaxRecipients` set there. Size is enforced by the API instead (see A.5).
- Session: `Mail()` stores the envelope from, `Rcpt()` appends envelope recipients, `Data()` calls `Accounts.SendMail` (PB `internal/services/smtp/smtp_backend.go:94-107`).
- `Accounts.CheckAuth` loops over every logged-in user's SMTP service until one accepts the credentials, and returns (userID, addrID) (PB `internal/services/smtp/accounts.go:59-73`). Per-user credential check: the bridge password must match (constant-time), and the username must equal an **enabled** address (PB `internal/services/useridentity/state.go:230-255`).
- Rate limiting: after 3 errors in close succession, later sends fail with `ErrTooManyErrors` for 20 s (PB `internal/services/smtp/accounts.go:32-34, 109-136`). Empty RCPT list gives `ErrInvalidRecipient` (`accounts.go:76-78`).
- Main routine: `Service.smtpSendMail` (PB `internal/services/smtp/smtp.go:55-189`), then `sendWithKey` (`smtp.go:192-291`).

### A.1 Parsing to draft
Order in `smtpSendMail`:
1. Envelope-from is resolved to an account address (`smtp.go:56-59`). A failure gives `ErrInvalidReturnPath`.
2. The whole body is read and hashed for dedup. `TryInsertWait` uses a 90 s wait deadline. A duplicate (same hash and same recipient set) is skipped and reported as success (`smtp.go:66-90`).
3. Parsed with `parser.New` (`smtp.go:93`). If the header has a `From:`, it **overrides** the envelope-from for address selection (`smtp.go:100-108`, `getMessageSender` `smtp.go:604-613`).
4. The address must have `Send==true` and `Status==Enabled`, else `ErrCannotSendFromAddress` (`smtp.go:110-113`).
5. Mail settings are fetched on every send (`smtp.go:116`).
6. With the address keyring: use only the **first** address key (`smtp.go:125`). `AttachEmptyTextPartIfNoneExists()` makes sure a text part exists, because the API requires one (`smtp.go:132`; impl PB `pkg/message/parser/parser.go:87-119`).
7. If `MailSettings.AttachPublicKey`, the armored public key is added as an `application/pgp-keys` attachment named `publickey - <name> - 0x<FPR8>.asc` (`smtp.go:135-151`; `parser.go:72-85`).
8. `message.ParseWithParser` (`smtp.go:154`) does the following, in PB `pkg/message/parser.go:112-159`:
   - decodes RFC2047-encoded CTE values, converts charsets to UTF-8 and fixes the HTML meta charset (`:174-215`).
   - patches Apple-Mail-style "text + inline image without Content-ID" (`:648-716`).
   - parses headers: `Message-ID` → `ExternalID`, `In-Reply-To`, `X-Forwarded-Message-Id` → `XForward`, `References` split on whitespace and commas (`:522-536`).
   - attachments: any `Content-Disposition: attachment` part, any `text/calendar` part, and any non-text leaf (`:217-267`).
   - `RichBody` joins all html/plain body parts, preferring html inside multipart/alternative. `PlainBody` uses the same walk preferring text/plain, with HTML converted by html2text (`:276-298, 302-341, 425-443`).
   - `MIMEBody` is the **whole re-serialised RFC822 message**, including attachments (`:162-170`). It is used only for PGP/MIME and ClearMIME packages.
   - `MIMEType` is `text/html` if any non-attachment html part exists, otherwise `text/plain` (`:403-421`).
9. The draft body is RichBody for text/html or PlainBody for text/plain. Any other type is rejected with `ErrUnsupportedOutgoingMIME` (`smtp.go:213-226`). **The draft is never multipart.** The multipart/mixed form only exists in send packages.
10. `createDraft` (`smtp.go:389-448`):
    - Fills in a missing Sender from `from`.
    - The sender must be one of the account's addresses, compared after `SanitizeEmail` drops the `+suffix`. A `+suffix` in the header is copied onto the canonical address (`constructEmail` `smtp.go:615-632`; `SanitizeEmail` PB `internal/usertypes/types.go:115-122`).
    - The ToList is filtered to envelope recipients (`smtp.go:417-419`).
    - **Any envelope recipient that is not in To/Cc/Bcc is added to BCCList**, which is how SMTP-only Bcc works (`smtp.go:422-428`).
    - Action: `ReplyAction` if In-Reply-To is set and differs from X-Forwarded-Message-Id; otherwise `ForwardAction`. That includes the case with no In-Reply-To at all (`smtp.go:430-441`).
    - Calls `CreateDraft` with `ParentID` (`smtp.go:443-447`).
    - GPA `CreateDraft` encrypts the body with the first address key, **without signing**, armors it and POSTs `/mail/v4/messages` (GPA `message_send.go:11-40`). Request types are in GPA `message_draft_types.go:9-38`, with Action enum Reply=0, ReplyAll=1, Forward=2, AutoResponse=3, ReadReceipt=4.
11. Attachments are uploaded in parallel (`createAttachments`, `smtp.go:450-532`):
    - Inline without a Content-ID becomes attachment.
    - Empty or unknown disposition becomes inline if a Content-ID is present, otherwise attachment.
    - `name` and `filename` are removed from the MIME params.
    - GPA `UploadAttachment` signs the plaintext detached with the address key, runs `EncryptAttachment` (separate KeyPacket and DataPacket) and POSTs multipart `/mail/v4/attachments` with MessageID, Filename, MIMEType, Disposition, ContentID, KeyPackets, DataPacket and Signature (GPA `attachment.go:25-80`).
    - Bridge then decrypts the returned KeyPackets to recover each attachment session key, giving the map `attID → SessionKey` (`smtp.go:509-519`).

### A.2 Recipient send preferences
Per recipient, in parallel (`getRecipients` `smtp.go:534-575`). The recipients are To+Cc+Bcc of the **draft returned by the API**.
- `GetPublicKeys(email)` → `GET /core/v4/keys?Email=` returns `Keys` and `RecipientType` (1 = internal, 2 = external) (GPA `keys.go:9-22`, `contact_types.go:14-19`). API code 33102 maps to "recipient does not exist" (PB `internal/services/smtp/errors.go:44`, `smtp.go:550-553`).
- Contact settings (`getContactSettings` `smtp.go:577-602`):
  - find the contact by email, fetch the contact, then `GetSettings(userKR, email, CardTypeSigned)`.
  - this reads the signed vCard group for that email: `X-PM-SCHEME` (pgp-inline / pgp-mime), `X-PM-MIMETYPE`, `X-PM-SIGN`, `X-PM-ENCRYPT`, `X-PM-ENCRYPT-UNTRUSTED` and `KEY` (pinned keys) (GPA `contact_types.go:74-160`, field names `contact_card.go:14-18`).
  - If the user has no contact for that address, the settings are empty.
- Mail settings: `DraftMIMEType`, `AttachPublicKey`, `Sign` (0/1 "sign external"), `PGPScheme` (GPA `mail_settings_types.go:5-19`).
- Resolution: `buildSendPrefs` = `setPGPSettings` → `setEncryptionPreferences(mailSettings)` → `setMIMEPreferences(composerMIME)` → `build()` (PB `internal/services/smtp/smtp_prefs.go:98-116`).

Decision table (PB `smtp_prefs.go`):

| Case | Encrypt | Sign | Scheme | MIME | Key |
|---|---|---|---|---|---|
| Internal (`RecipientType==1`), `:291-296, 330-361` | always | always | internal → **InternalScheme(1)** | vCard X-PM-MIMETYPE if set, else DraftMIMEType default (`:594`). Composer text/plain forces text/plain (`:612-614`) | `pickSendingKey`: first API key whose fingerprint matches a pinned vCard key, else the first API key (`:377-425`). The "ask user to trust" case is not implemented (`:416`). Error if no API keys (`:336-338`) |
| External with usable API/WKD keys, `:300-304, 443-484` | `EncryptUntrusted` (default **true** when unset, `:65-69`) | true if encrypting, else vCard Sign if set | vCard scheme, else `MailSettings.PGPScheme` (`:576-584`) | pgp-mime → multipart/mixed, pgp-inline → text/plain (`:469-474, 605-611`) | `pickSendingKey`. Keys that cannot be imported are dropped (`:313-324`) |
| External, no keys, `:486-540` | vCard `X-PM-ENCRYPT` (default false) | vCard Sign if set. Forced true if Encrypt. Else defaults to `MailSettings.Sign>0` (`:566-572`) | vCard scheme, else mail-settings PGPScheme | if signing: scheme decides (multipart/mixed or text/plain). Else vCard MIME, else DraftMIMEType. Composer text/plain overrides | first pinned vCard key (`:519-537`) |

`build()` (`smtp_prefs.go:233-267`) maps these to the wire values:
- `SignatureType`: Detached(1) if signing, else None(0).
- `EncryptionScheme`: internal → 1. Sign+Encrypt → PGPInline(8) if pgp-inline, else PGPMIME(16). Sign without Encrypt → ClearScheme(4) if pgp-inline, else **ClearMIME(32)**. Neither → ClearScheme(4).
- **EncryptedOutsideScheme(2)** is never produced by Bridge.
- Enum source: GPA `message_send_types.go:11-28` (Internal=1, EncryptedOutside=2, Clear=4, PGPInline=8, PGPMIME=16, ClearMIME=32; NoSignature=0, Detached=1, Attached=2).

### A.3 Package building per scheme
`createSendReq` (PB `internal/services/smtp/smtp_packages.go:33-70`) groups recipients:
- **PGPMIME(16) + ClearMIME(32)** go into one `AddMIMEPackage(addrKR, MIMEBody, recs)` (`:42-46`).
- **Internal(1), Clear(4) and PGPInline(8)** are split by MIME type into `AddTextPackage(... RichBody, text/html ...)` and `AddTextPackage(... PlainBody, text/plain ...)`. A multipart/mixed recipient in this group is an error (`:48-67`).
- So a single request holds at most 3 packages: html, plain and mime. The request is `SendDraftReq{Packages}` (GPA `message_send_types.go:98-100`).

How each package body is encrypted: GPA `encSplit` (GPA `message_send_types.go:291-308`) **encrypts and signs** the body with the sender's address key (`kr.Encrypt(msg, kr)`). It then splits the result into a key packet and a data packet, and decrypts the session key locally. The package `Body` is base64 of the **data packet only** (`:48-56`). Each package has its own body session key.

| Scheme | Package | Per-recipient `MessageRecipient` | Package-level clear keys |
|---|---|---|---|
| Internal 1 (GPA `:245-283`) | text (html/plain) | `Type=1`, `Signature=1`, `BodyKeyPacket` = body session key encrypted to the recipient's pubkey, `AttachmentKeyPackets[attID]` = each attachment session key encrypted to the recipient's pubkey | none. Encrypt is required (`:229-231`) |
| PGPInline 8 (GPA `:233-235, 245-283`) | text/plain only | same as internal | none |
| Clear 4 (GPA `:238-243`) | text | `Type=4`, `Signature` 0 or 1, no key packets | `BodyKey{Key(base64),Algorithm}` and `AttachmentKeys[attID]` **sent in clear** so the server can decrypt and send plaintext. Sign without encrypt is only valid for text/plain (`:219-227`) |
| PGPMIME 16 (GPA `:167-177`) | multipart/mixed (whole RFC822 incl. attachments) | `Type=16`, `Signature=1` (Detached is required for every MIME recipient, `:157-159`), `BodyKeyPacket` encrypted to the recipient's key. No attachment keys, because attachments are inside the MIME body | none |
| ClearMIME 32 (GPA `:179-183`) | multipart/mixed | `Type=32`, `Signature=1` | `BodyKey` in clear |

- `MessagePackage.Type` is the bitwise OR of all recipient schemes in that package (GPA `:190, 285`).
- Bridge does **not** compute a separate detached signature for the body. It sends `Signature=1` and a data packet that carries an embedded signature (from `encSplit`). Producing the detached or PGP/MIME signature for external recipients therefore seems to happen server-side. This is an inference: the exact server behaviour was not found in either repo.
- The final call is `SendDraft` → `POST /mail/v4/messages/{draftID}`. The response field `Sent` is the sent message (GPA `message_send.go:75-87`; Bridge `smtp.go:276`).

### A.4 Sent message handling
- **Bridge relies on the API** to place the sent copy in Sent. It does not import or append the message itself. The response's `Sent.ID` is only recorded in the send recorder (`smtp.go:179`). The message then reaches IMAP through the event loop (create/update events for messages flagged Sent; see B.2).
- **Dedup (`sendrecorder`)**:
  - The hash is `rfc822.GetMessageHash` over the leaf Content-Type, Content-Disposition and decoded bodies (PB `internal/services/sendrecorder/recorder.go:268-275`). Entries expire after 30 min (`recorder.go:34`).
  - SMTP: a second identical send to the same recipient set within that window is dropped as success (`smtp.go:84-90`). On failure the entry is removed (`smtp.go:95-97, 183-185`).
  - IMAP APPEND (clients saving to Sent): if the literal's hash and To/Cc/Bcc match a recorded send, Bridge waits up to 90 s for the send to finish. It then returns the **server's** sent message, fetched and rebuilt, instead of importing a duplicate (PB `internal/services/imapservice/connector.go:286-331`).
- **Threading / ParentID** (`getParentID` `smtp.go:293-387`):
  - The references used are `References` + `In-Reply-To` (`smtp.go:203-206`).
  - Internal refs (`<id>@protonmail.internalid`, `message.InternalIDDomain`) are looked up by ID. A non-draft match becomes the parent. Draft matches are collected and **deleted after a successful send** (Apple Mail case) (`:316-343, 282-288`).
  - Otherwise the **last** external reference is looked up by `ExternalID`:
    - exactly one match is used only if it has the Sent or Received flag;
    - several matches → the first one with the Sent flag;
    - in split mode the search is limited to the authenticated address (`:349-384`).
  - Answered/forwarded flags on the parent: Bridge only passes `ParentID` and `Action` to CreateDraft. Setting IsReplied/IsForwarded is left to the API (inferred; no client-side flag update found).
  - IMAP flag mapping for these flags: `IsReplied/IsRepliedAll` → `\Answered`, `IsForwarded` → `$Forwarded` (PB `internal/services/imapservice/helpers.go:70-76`).
- **From validation**: the address must belong to the account (`GetAddr` is case-insensitive after `+` stripping, PB `internal/services/useridentity/state.go:75-83`), and it must have `Send` set and be enabled (`smtp.go:110-113`). In combined mode any owned address can be used, whatever login was used. `ErrSenderAddressNotOwned` is a second check in `createDraft` (`smtp.go:408-414`).

### A.5 Gotchas
- API error mapping on CreateDraft (HTTP 422): 2001 → validation failed, **2024 → message too large**, 2002 → invalid recipient list (PB `errors.go:44-47`, `smtp.go:242-254`). Bridge has no local size limit.
- **Bcc header**: Bridge does not strip a `Bcc:` header from `MIMEBody`. Any Bcc header the client leaves in is serialised into PGP/MIME and ClearMIME bodies, because they are the re-written original (`parser.go:162-170`). No stripping code was found.
- Inline images:
  - inline disposition without a CID becomes an attachment (`smtp.go:472-491`);
  - Apple Mail-style text+image parts are rewritten into HTML (`parser.go:648-716`).
- In the text packages, inline images and attachments are separate uploaded attachments. For the MIME package they are embedded in the body.
- **External clear + "Sign external" setting**: recipients become `ClearMIME(32)` with `multipart/mixed` and `Signature=1`, whose PGP/MIME signing seems to be done server-side (inference, see A.3). If the scheme is pgp-inline they become `Clear(4)`, text/plain, signed.
- A message whose only body is HTML still produces a text/plain package for plain-preferring recipients, using the html2text output (`parser.go:425-443`).
- The address's **first key** is used for everything: draft, attachments and package signing (`smtp.go:125`; GPA `message_send.go:16`, `attachment.go:30`).
- Without In-Reply-To, the draft action defaults to `ForwardAction` (`smtp.go:439-441`). It only matters if a ParentID was found from References.

---

## Part B — Sync and events

### B.1 Initial sync
- `Handler.run` (PB `internal/services/syncservice/handler.go:158-262`) works in stages, each checkpointed in the vault `SyncStatus` (PB `internal/vault/types_user.go:67-76`: HasLabels, HasMessages, LastMessageID, FailedMessageIDs; message count elsewhere):
  1. Labels: `SyncLabels`, then `HasLabels=true` (`:180-191`).
  2. Total count from `GetGroupedMessageCount`, using the AllMail (5) total (`:193-217`).
  3. Messages are run through a 4-stage pipeline (`NumSyncStages=4`, `:35`), then `HasMessages=true` (`:221-256`).
- Retries use a 20 s cooldown (`:34, 136-137`).
- If sync is already complete, only labels are re-synced (`:169-178`).
- Pipeline (PB `internal/services/syncservice/service.go:56-59`): metadata → download → build → apply.
  - **Metadata**: `GetMessageMetadataPage(page 0, size 128, Desc:true)`, then repeated with `EndID=lastMessageID`. The first result is dropped if it equals EndID. So it is **newest-first keyset pagination**, `MetadataPageSize=128` (`stage_metadata.go:61-62, 158-241`).
  - Messages are batched into download requests of at most 64 messages (`MetadataMaxMessages`) or up to the memory budget (`:219-234`).
  - Resume starts from `SyncStatus.LastMessageID` (`:144-156`).
  - **Download**: `GetMessage(id)` (full, encrypted) plus `GetAttachmentInto` for each attachment, with an in-memory cache (`stage_download.go:199-238`). Parallelism goes up to 32, scaled back on 429/5xx (`limits.go:60-61`, `stage_download.go:240-297`). Memory budgets are 40–128 MB download and 64–128 MB build, scaled with `MaxSyncMemory` (`limits.go:46-121`).
  - **Build**: decrypt to RFC822 (stage_build.go). **Apply**: `ApplySyncUpdates` into Gluon (`stage_apply.go:59-87`).
  - Checkpoint: each finished child batch calls `SetLastMessageID(lastID, count)` (`job.go:107-117, 198-203`).
- Interaction with events:
  - before sync, the current event ID is stored as `StartSyncEventID` (PB `internal/services/imapservice/service.go:752-767`);
  - during sync a reduced handler applies message create/update events (labels are ignored) (`service_sync_events.go:33-80`; dispatch `service.go:545-563`);
  - when sync finishes, the event loop is **rewound to StartSyncEventID** and replays from there (`service.go:463-524`). Event application is therefore effectively idempotent.

### B.2 Event loop
- Poll period is 20 s plus up to 20 s jitter (PB `internal/user/user.go:56-57, 241-247`).
- The first event ID comes from the vault. If there is none, the latest ID is fetched (`internal/services/userevents/service.go:171-200`).
- `GetEvent` → `GET /core/v4/events/{id}`, following `More` for up to 50 chained events (GPA `event.go:25-56, 104-113`).
- Each event is published to subscribers in a fixed order: Refresh, User, Address, Label, Message, UsedSpace (`userevents/service.go:45-52`). The new event ID is stored only after every subscriber succeeds (`:286-313`).
- Error handling:
  - network, 429/5xx, EOF and cancellation errors are retried on the next tick;
  - any other error emits `UserBadEvent`, pauses the loop and asks the user to resync (`:384-448`).
- The loop pauses when the connection goes down (`:244-251`).
- Message events (PB `internal/services/imapservice/service_message_events.go:41-148`):
  - **Create** builds the message and adds it.
  - **Update/UpdateFlags**: for a draft, or a message with the Sent flag, under `EventUpdate` the full message is re-fetched and replaced (`:71-92, 217-285`). Otherwise the label set and flags are replaced from the metadata (`NewMessageMailboxesUpdated`, `:287-311`). If Gluon does not know the message, it is created (`:112-131`).
  - **Delete** removes the message from every connector (`:313-325`).
- **Refresh** (`Refresh&RefreshMail`, GPA `event_types.go:77-88`) means a full resync: reload user/addresses, cancel sync, drop and rebuild the IMAP connectors, clear the sync status and start again (`imapservice/service.go:291-321`). A manual "repair" goes through the same path (`:385-390`).
- **Avoiding double-apply**: no explicit "ignore my own change" filter was found. The connector calls the API, Gluon updates its local state, and the later event carries **absolute** state (the full label list and flags), so re-applying it changes nothing (`service_message_events.go:293-299`). Sends are de-duplicated with the send recorder (A.4).

### B.3 Labels and folders
- System label IDs (GPA `label_types.go:8-21`): Inbox 0, AllDrafts 1, AllSent 2, Trash 3, Spam 4, AllMail 5, Archive 6, Sent 7, Drafts 8, Outbox 9, Starred 10, AllScheduled 12. No constants for Snoozed or "Almost All Mail" (15) exist in GPA or Bridge (searched; not found).
- Label types: Label 1, ContactGroup 2, Folder 3, System 4 (GPA `label_types.go:83-89`).
- Exposed as IMAP (`WantLabel`, PB `internal/services/imapservice/helpers.go:141-178`): Inbox, Trash, Spam, AllMail, Archive, Sent, Drafts, Starred, AllScheduled ("Scheduled"), plus all user labels and folders except contact groups.
- Hidden: AllDrafts, AllSent, Outbox.
- Naming: user folders are under `Folders/…` and labels under `Labels/…` (`connector.go:746-748`, `imap_updates.go:115-135`).
- Special-use attributes: \Trash, \Junk, \All, \Archive, \Sent, \Drafts, \Flagged (Starred) (`imap_updates.go:38-64`).
- All Mail is hidden unless "show All Mail" is on. Scheduled is hidden if empty (`connector.go:241-254`).
- Operations:
  - Add to mailbox = `LabelMessages`. This is not allowed for AllMail or Scheduled (`connector.go:387-393`).
  - Remove = `UnlabelMessages` (behaviour gated by a feature flag), again not allowed for AllMail or Scheduled (`:405-424, 521-529`).
  - **Folder exclusivity** comes from the server: labelling into a folder or system folder moves the message. Bridge only marks the old IMAP location as expunged when the source is a label or the target is a folder or system folder (`:625-697`).
  - Moves Inbox↔Sent are refused (`:626-631`).
- **Delete/expunge**: permanent `DeleteMessage` happens only when removing from **Trash or Drafts** *and* the message has no other wanted labels besides AllMail, AllDrafts, AllSent and AllScheduled (`:426-515`). **Spam is not a permanent-delete location** in this code. Removing from any other mailbox only unlabels it. "Move to Trash" is the IMAP client's MOVE, which becomes a Trash label.
- APPEND to All Mail is refused (`:287-289`). APPEND sets flags: Inbox → Received, Sent → Sent, otherwise Received if the message has a `Received:` header, else Sent (`:333-360`).
- Flags: `\Seen` ↔ MarkRead/MarkUnread (`:699-705`). `\Flagged` ↔ Starred label 10 (`:707-713`). `\Draft` comes from IsDraft. Forwarded ↔ MarkMessagesForwarded (`:724-730`). The mapping back from metadata is in `helpers.go:55-79`.

### B.4 Multiple accounts and address modes
- `Bridge.users map[string]*user.User` (PB `internal/bridge/bridge.go:71-72`).
- One vault file `vault.enc` is AES-GCM encrypted with a key held in the OS keychain, with an insecure fallback (`internal/vault/vault.go:57-76`, `internal/app/vault.go:71-90`).
- Per-user `UserData`: auth UID/refresh, KeyPass, BridgePass, GluonKey, AddressMode, SyncStatus and EventID (`internal/vault/types_user.go:24-45`).
- Each user runs its own services (events, identity, SMTP, IMAP, telemetry, notifications) in an `OrderedCancelGroup` (`internal/user/user.go:235, 331-358`). One `syncservice` pipeline is shared by the whole bridge (`internal/bridge/bridge.go:321`).
- **Combined mode** (the default, `types_user.go:88`): one IMAP connector on the primary address, with all addresses' mail in one mailbox tree. Login works with any enabled address (`imapservice/service.go:601-623`, `connector.go:186-197`).
- **Split mode**: one connector (its own IMAP account and mailbox tree) per address, and IMAP login must match that address. In SMTP, split mode only limits the parent-ID lookup to the authenticated address (`smtp.go:320-327, 352-354`).
- Switching mode clears the sync status and rebuilds the connectors, which means a full resync (`imapservice/service.go:702-732`, `internal/user/user.go:448-464`).
- A single bridge password per user is used for both IMAP and SMTP (`useridentity/state.go:240`).

### B.5 GUI architecture
- **Two processes.** `bridge-gui` is a C++/Qt6 QML application. It starts the Go `bridge` binary with `--grpc --parent-pid <pid>` and talks to it over local, TLS-secured gRPC (PB `internal/frontend/bridge-gui/README.md:1-22`, `bridge-gui/bridge-gui/main.cpp:226-239`). The proto is in `internal/frontend/grpc/bridge.proto`.
- The Go binary picks its frontend from flags: `--cli` is an interactive ishell CLI in-process, `--noninteractive` runs headless, `--grpc` is the GUI backend (PB `internal/app/frontend.go:47-69`, `internal/frontend/cli/frontend.go:34-60`).
- A launcher picks `bridge-gui`, or `bridge` when in CLI mode (PB `cmd/launcher/main.go:51-52, 133-148`).
