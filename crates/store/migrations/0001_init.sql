-- SPDX-License-Identifier: AGPL-3.0-or-later
CREATE TABLE kv (
    key   TEXT PRIMARY KEY,
    value BLOB NOT NULL
);

CREATE TABLE accounts (
    id              TEXT PRIMARY KEY,            -- JMAP accountId (opaque)
    email           TEXT NOT NULL UNIQUE COLLATE NOCASE,
    proton_user_id  TEXT NOT NULL,
    display_name    TEXT NOT NULL DEFAULT '',
    status          TEXT NOT NULL DEFAULT 'active',  -- active | needs_login | error
    status_detail   TEXT NOT NULL DEFAULT '',
    secrets         BLOB,                        -- sealed: uid, tokens, key passphrase
    event_id        TEXT,
    sync_labels     INTEGER NOT NULL DEFAULT 0,
    sync_messages   INTEGER NOT NULL DEFAULT 0,
    sync_cursor     TEXT,
    last_event_at   INTEGER,
    last_sync_at    INTEGER,
    created_at      INTEGER NOT NULL
);

CREATE TABLE tokens (
    id          TEXT PRIMARY KEY,
    account_id  TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    hash        BLOB NOT NULL UNIQUE,
    created_at  INTEGER NOT NULL,
    last_used   INTEGER,
    expires_at  INTEGER,
    revoked     INTEGER NOT NULL DEFAULT 0
);

-- Per-account, per-type modification sequence and change log.
CREATE TABLE states (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    modseq     INTEGER NOT NULL DEFAULT 0,
    low_water  INTEGER NOT NULL DEFAULT 0,      -- oldest modseq still answerable
    PRIMARY KEY (account_id, kind)
);

CREATE TABLE changelog (
    account_id TEXT NOT NULL,
    kind       TEXT NOT NULL,
    modseq     INTEGER NOT NULL,
    obj_id     TEXT NOT NULL,
    op         TEXT NOT NULL,                   -- c | u | d
    at         INTEGER NOT NULL
);
CREATE INDEX changelog_lookup ON changelog(account_id, kind, modseq);

CREATE TABLE mailboxes (
    rowid_     INTEGER PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    id         TEXT NOT NULL,                   -- JMAP id
    proton_id  TEXT NOT NULL,
    name       TEXT NOT NULL,
    parent_id  TEXT,                            -- JMAP id of parent
    role       TEXT,
    kind       TEXT NOT NULL,                   -- system | folder | label
    sort_order INTEGER NOT NULL DEFAULT 0,
    color      TEXT NOT NULL DEFAULT '',
    UNIQUE (account_id, id),
    UNIQUE (account_id, proton_id)
);

CREATE TABLE threads (
    rowid_     INTEGER PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    id         TEXT NOT NULL,
    thread_key TEXT NOT NULL,                   -- ConversationID or local key
    UNIQUE (account_id, id),
    UNIQUE (account_id, thread_key)
);

CREATE TABLE emails (
    rowid_       INTEGER PRIMARY KEY,
    account_id   TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    id           TEXT NOT NULL,
    proton_id    TEXT NOT NULL,
    thread_id    TEXT NOT NULL,                 -- JMAP thread id
    address_id   TEXT NOT NULL DEFAULT '',
    external_id  TEXT NOT NULL DEFAULT '',      -- Message-ID without brackets
    subject      TEXT NOT NULL DEFAULT '',
    sender       TEXT NOT NULL DEFAULT '[]',    -- JSON EmailAddress[]
    to_          TEXT NOT NULL DEFAULT '[]',
    cc           TEXT NOT NULL DEFAULT '[]',
    bcc          TEXT NOT NULL DEFAULT '[]',
    reply_to     TEXT NOT NULL DEFAULT '[]',
    received_at  INTEGER NOT NULL,
    size         INTEGER NOT NULL DEFAULT 0,
    unread       INTEGER NOT NULL DEFAULT 0,
    starred      INTEGER NOT NULL DEFAULT 0,
    flags        INTEGER NOT NULL DEFAULT 0,
    replied      INTEGER NOT NULL DEFAULT 0,
    forwarded    INTEGER NOT NULL DEFAULT 0,
    is_draft     INTEGER NOT NULL DEFAULT 0,
    num_attachments INTEGER NOT NULL DEFAULT 0,
    preview      TEXT,
    UNIQUE (account_id, id),
    UNIQUE (account_id, proton_id)
);
CREATE INDEX emails_received ON emails(account_id, received_at DESC);
CREATE INDEX emails_thread ON emails(account_id, thread_id);
CREATE INDEX emails_external ON emails(account_id, external_id);

CREATE TABLE email_mailboxes (
    email_rowid INTEGER NOT NULL REFERENCES emails(rowid_) ON DELETE CASCADE,
    mailbox_id  TEXT NOT NULL,
    PRIMARY KEY (email_rowid, mailbox_id)
) WITHOUT ROWID;
CREATE INDEX email_mailboxes_mb ON email_mailboxes(mailbox_id);

-- Keywords Proton cannot store, kept locally (decision 4).
CREATE TABLE email_keywords (
    email_rowid INTEGER NOT NULL REFERENCES emails(rowid_) ON DELETE CASCADE,
    keyword     TEXT NOT NULL,
    PRIMARY KEY (email_rowid, keyword)
) WITHOUT ROWID;

-- Decrypted RFC 5322 message, fetched on demand.
CREATE TABLE bodies (
    email_rowid INTEGER PRIMARY KEY REFERENCES emails(rowid_) ON DELETE CASCADE,
    raw         BLOB NOT NULL,
    fetched_at  INTEGER NOT NULL
);

-- Blob ids handed to clients.
CREATE TABLE blobs (
    id          TEXT PRIMARY KEY,
    account_id  TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,                  -- email | part | upload
    email_rowid INTEGER,
    part        TEXT,                           -- part id within the message
    data        BLOB,                           -- uploads only
    mime_type   TEXT NOT NULL DEFAULT 'application/octet-stream',
    created_at  INTEGER NOT NULL
);
CREATE INDEX blobs_email ON blobs(email_rowid, part);

CREATE TABLE identities (
    rowid_     INTEGER PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    id         TEXT NOT NULL,
    proton_id  TEXT NOT NULL,
    email      TEXT NOT NULL,
    name       TEXT NOT NULL DEFAULT '',
    may_send   INTEGER NOT NULL DEFAULT 1,
    sort_order INTEGER NOT NULL DEFAULT 0,
    UNIQUE (account_id, id),
    UNIQUE (account_id, proton_id)
);

CREATE TABLE submissions (
    rowid_      INTEGER PRIMARY KEY,
    account_id  TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    id          TEXT NOT NULL,
    identity_id TEXT NOT NULL,
    email_id    TEXT NOT NULL,
    thread_id   TEXT NOT NULL,
    envelope    TEXT NOT NULL,                  -- JSON
    send_at     INTEGER NOT NULL,
    undo_status TEXT NOT NULL DEFAULT 'final',
    sent_proton_id TEXT,
    UNIQUE (account_id, id)
);

-- Recently sent messages, to resolve a client's copy into Sent to the server's copy.
CREATE TABLE sent_recorder (
    account_id TEXT NOT NULL,
    hash       TEXT NOT NULL,
    proton_id  TEXT NOT NULL,
    at         INTEGER NOT NULL,
    PRIMARY KEY (account_id, hash)
);

-- Full-text index (contentless; text lives in the body cache).
CREATE VIRTUAL TABLE email_fts USING fts5(
    subject, addresses, body,
    content = '', contentless_delete = 1, tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TABLE fts_indexed (
    email_rowid INTEGER PRIMARY KEY,
    with_body   INTEGER NOT NULL DEFAULT 0
);
