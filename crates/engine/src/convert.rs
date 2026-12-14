// SPDX-License-Identifier: AGPL-3.0-or-later
//! Proton → store conversions: labels to mailboxes, metadata to email rows.

use pmbj_proton::types::{
    Label, MailAddress, MessageMetadata, label_type, message_flag, system_label,
};
use pmbj_store::emails::EmailUpsert;
use pmbj_store::mailboxes::MailboxUpsert;
use serde_json::json;

/// System mailboxes we expose, with JMAP roles (RFC 8621 §2, RFC 8457) and order.
/// AllDrafts, AllSent, Outbox and Starred are hidden, as Bridge hides them.
pub const SYSTEM_MAILBOXES: &[(&str, &str, Option<&str>, i64)] = &[
    (system_label::INBOX, "Inbox", Some("inbox"), 1),
    (system_label::DRAFTS, "Drafts", Some("drafts"), 2),
    (system_label::SENT, "Sent", Some("sent"), 3),
    (system_label::ARCHIVE, "Archive", Some("archive"), 4),
    (system_label::SPAM, "Spam", Some("junk"), 5),
    (system_label::TRASH, "Trash", Some("trash"), 6),
    (system_label::ALL_MAIL, "All Mail", Some("all"), 7),
    (system_label::ALL_SCHEDULED, "Scheduled", None, 8),
];

/// Labels that can be neither added nor removed directly.
pub const IMMUTABLE_LABELS: &[&str] = &[system_label::ALL_MAIL, system_label::ALL_SCHEDULED];

/// Folder-like system labels: a message is in at most one of these plus user folders.
pub const SYSTEM_FOLDERS: &[&str] = &[
    system_label::INBOX,
    system_label::DRAFTS,
    system_label::SENT,
    system_label::ARCHIVE,
    system_label::SPAM,
    system_label::TRASH,
];

#[must_use]
pub fn system_mailboxes() -> Vec<MailboxUpsert> {
    SYSTEM_MAILBOXES
        .iter()
        .map(|(id, name, role, order)| MailboxUpsert {
            proton_id: (*id).to_owned(),
            name: (*name).to_owned(),
            parent_proton_id: None,
            role: role.map(str::to_owned),
            kind: "system".to_owned(),
            sort_order: *order,
            color: String::new(),
        })
        .collect()
}

/// Converts a user label or folder. Returns `None` for contact groups and system labels.
#[must_use]
pub fn user_mailbox(l: &Label, order: i64) -> Option<MailboxUpsert> {
    let kind = match l.kind {
        label_type::FOLDER => "folder",
        label_type::LABEL => "label",
        _ => return None,
    };
    Some(MailboxUpsert {
        proton_id: l.id.clone(),
        name: l.name.clone(),
        parent_proton_id: (!l.parent_id.is_empty()).then(|| l.parent_id.clone()),
        role: None,
        kind: kind.to_owned(),
        sort_order: 100 + order,
        color: l.color.clone(),
    })
}

/// Parents before children, so parent ids resolve on insert.
pub fn sort_parents_first(labels: &mut [Label]) {
    labels.sort_by_key(|l| l.path.matches('/').count());
}

fn addr_json(list: &[MailAddress]) -> String {
    let v: Vec<_> = list
        .iter()
        .filter(|a| !a.address.is_empty())
        .map(|a| json!({ "name": if a.name.is_empty() { serde_json::Value::Null } else { json!(a.name) }, "email": a.address }))
        .collect();
    serde_json::Value::Array(v).to_string()
}

/// Thread key: Proton's conversation when present, else the message alone.
#[must_use]
pub fn thread_key(m: &MessageMetadata) -> String {
    match m.conversation_id.as_deref() {
        Some(c) if !c.is_empty() => format!("c:{c}"),
        _ => format!("m:{}", m.id),
    }
}

#[must_use]
pub fn email_upsert(m: &MessageMetadata) -> EmailUpsert {
    let sender = m.sender.clone().map(|s| vec![s]).unwrap_or_default();
    EmailUpsert {
        proton_id: m.id.clone(),
        thread_key: thread_key(m),
        address_id: m.address_id.clone(),
        external_id: m
            .external_id
            .trim_matches(|c| c == '<' || c == '>')
            .to_owned(),
        subject: m.subject.clone(),
        from: addr_json(&sender),
        to: addr_json(&m.to_list),
        cc: addr_json(&m.cc_list),
        bcc: addr_json(&m.bcc_list),
        reply_to: addr_json(&m.reply_tos),
        received_at: m.time,
        size: m.size,
        unread: m.unread,
        starred: m.starred(),
        flags: m.flags,
        replied: m.is_replied
            || m.is_replied_all
            || m.flags & (message_flag::REPLIED | message_flag::REPLIED_ALL) != 0,
        forwarded: m.is_forwarded || m.flags & message_flag::FORWARDED != 0,
        is_draft: m.is_draft(),
        num_attachments: m.num_attachments,
        label_ids: m.label_ids.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_maps_keywords_and_threads() {
        let m = MessageMetadata {
            id: "p1".into(),
            label_ids: vec!["0".into(), "5".into(), "10".into()],
            flags: message_flag::RECEIVED | message_flag::REPLIED,
            unread: true,
            sender: Some(MailAddress {
                name: "Ann".into(),
                address: "ann@x.org".into(),
            }),
            external_id: "<abc@x.org>".into(),
            ..Default::default()
        };
        let e = email_upsert(&m);
        assert!(e.starred && e.replied && !e.is_draft && e.unread);
        assert_eq!(e.thread_key, "m:p1");
        assert_eq!(e.external_id, "abc@x.org");
        assert!(e.from.contains("ann@x.org"));
        let with_conv = MessageMetadata {
            conversation_id: Some("c9".into()),
            ..m
        };
        assert_eq!(thread_key(&with_conv), "c:c9");
    }

    #[test]
    fn contact_groups_are_not_mailboxes() {
        let l = Label {
            id: "g".into(),
            kind: label_type::CONTACT_GROUP,
            ..Default::default()
        };
        assert!(user_mailbox(&l, 0).is_none());
    }
}
