## How Proton maps to JMAP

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

`Email/query` supports the `header` filter for `Message-ID` only.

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
