// SPDX-License-Identifier: AGPL-3.0-or-later
//! Write-through of JMAP changes to Proton, following Bridge's label semantics
//! (`imapservice/connector.go:387-730`): folders are exclusive and the server
//! moves a message when it is labelled into one; All Mail and Scheduled are
//! computed; permanent deletion is an explicit destroy.
//!
//! Every write is confirmed by re-reading metadata from Proton and applying it
//! to the store at once, so the client sees its own change immediately and the
//! later event is a no-op.

use std::collections::BTreeSet;

use pmbj_proton::api;
use pmbj_proton::types::label_type;
use pmbj_store::emails::EmailRow;
use pmbj_store::mailboxes::MailboxRow;

use crate::account::Account;
use crate::convert::{IMMUTABLE_LABELS, SYSTEM_FOLDERS, email_upsert};
use crate::{Engine, Error, Result};

/// Re-reads metadata for these messages and applies it; removes ones Proton no longer has.
pub async fn refresh(engine: &Engine, acc: &Account, proton_ids: &[String]) -> Result<()> {
    if proton_ids.is_empty() {
        return Ok(());
    }
    let metas = api::message_metadata_by_ids(&acc.http, proton_ids).await?;
    let _guard = acc.apply_lock.lock().await;
    for m in &metas {
        engine.store().upsert_email(&acc.id, &email_upsert(m))?;
    }
    for id in proton_ids {
        if !metas.iter().any(|m| &m.id == id) {
            engine.store().delete_email_by_proton(&acc.id, id)?;
        }
    }
    engine.notify(&acc.id);
    Ok(())
}

/// Sets `$seen`, `$flagged` and `$forwarded` (each `None` = unchanged).
pub async fn set_flags(
    engine: &Engine,
    acc: &Account,
    rows: &[EmailRow],
    seen: Option<bool>,
    flagged: Option<bool>,
    forwarded: Option<bool>,
) -> Result<()> {
    let pick = |f: &dyn Fn(&EmailRow) -> bool| -> Vec<String> {
        rows.iter()
            .filter(|r| f(r))
            .map(|r| r.proton_id.clone())
            .collect()
    };
    if let Some(s) = seen {
        let ids = pick(&|r| r.unread == s);
        if !ids.is_empty() {
            if s {
                api::mark_read(&acc.http, &ids).await?
            } else {
                api::mark_unread(&acc.http, &ids).await?
            }
        }
    }
    if let Some(f) = flagged {
        let ids = pick(&|r| r.starred != f);
        if !ids.is_empty() {
            if f {
                api::label_messages(&acc.http, "10", &ids).await?;
            } else {
                api::unlabel_messages(&acc.http, "10", &ids).await?;
            }
        }
    }
    if let Some(f) = forwarded {
        let ids = pick(&|r| r.forwarded != f);
        if !ids.is_empty() {
            if f {
                api::mark_forwarded(&acc.http, &ids).await?
            } else {
                api::mark_unforwarded(&acc.http, &ids).await?
            }
        }
    }
    let ids: Vec<String> = rows.iter().map(|r| r.proton_id.clone()).collect();
    refresh(engine, acc, &ids).await
}

fn is_folder(m: &MailboxRow) -> bool {
    m.kind == "folder" || (m.kind == "system" && SYSTEM_FOLDERS.contains(&m.proton_id.as_str()))
}

/// Validates a requested mailbox set. Returns an error message for the client.
pub fn validate_mailboxes(
    all: &[MailboxRow],
    target: &BTreeSet<String>,
) -> std::result::Result<(), String> {
    if target.is_empty() {
        return Err("an email must be in at least one mailbox".into());
    }
    let mut folders = 0;
    for id in target {
        let m = all
            .iter()
            .find(|m| &m.id == id)
            .ok_or_else(|| format!("unknown mailbox {id}"))?;
        if is_folder(m) {
            folders += 1;
        }
    }
    if folders > 1 {
        return Err(
            "an email can be in only one folder (Inbox, Archive, Trash, ... or a user folder)"
                .into(),
        );
    }
    Ok(())
}

/// Moves/labels an email so its mailboxes match `target` as far as Proton allows.
/// If `target` has no folder, the current folder is kept (Proton messages always
/// have a location); the caller reports the resulting set back to the client.
pub async fn set_mailboxes(
    engine: &Engine,
    acc: &Account,
    row: &EmailRow,
    target: &BTreeSet<String>,
) -> Result<()> {
    let all = engine.store().mailboxes(&acc.id)?;
    validate_mailboxes(&all, target).map_err(Error::Invalid)?;
    let by_id = |id: &String| all.iter().find(|m| &m.id == id);
    let ids = vec![row.proton_id.clone()];

    let new_folder = target.iter().filter_map(by_id).find(|m| is_folder(m));
    let old_folder = row
        .mailbox_ids
        .iter()
        .filter_map(by_id)
        .find(|m| is_folder(m));
    if let Some(nf) = new_folder
        && old_folder.map(|o| &o.id) != Some(&nf.id)
    {
        api::label_messages(&acc.http, &nf.proton_id, &ids).await?;
    }
    for m in target
        .iter()
        .filter(|id| !row.mailbox_ids.contains(*id))
        .filter_map(by_id)
    {
        if !is_folder(m) && !IMMUTABLE_LABELS.contains(&m.proton_id.as_str()) {
            api::label_messages(&acc.http, &m.proton_id, &ids).await?;
        }
    }
    for m in row
        .mailbox_ids
        .iter()
        .filter(|id| !target.contains(*id))
        .filter_map(by_id)
    {
        if !is_folder(m) && !IMMUTABLE_LABELS.contains(&m.proton_id.as_str()) {
            api::unlabel_messages(&acc.http, &m.proton_id, &ids).await?;
        }
    }
    refresh(engine, acc, &ids).await
}

/// Permanently deletes emails (JMAP destroy, RFC 8621 §4.6).
pub async fn destroy(engine: &Engine, acc: &Account, rows: &[EmailRow]) -> Result<()> {
    let ids: Vec<String> = rows.iter().map(|r| r.proton_id.clone()).collect();
    api::delete_messages(&acc.http, &ids).await?;
    let _guard = acc.apply_lock.lock().await;
    for id in &ids {
        engine.store().delete_email_by_proton(&acc.id, id)?;
    }
    engine.notify(&acc.id);
    Ok(())
}

/// Creates a user folder or label; returns the new mailbox's JMAP id.
pub async fn create_mailbox(
    engine: &Engine,
    acc: &Account,
    name: &str,
    parent: Option<&MailboxRow>,
    folder: bool,
) -> Result<String> {
    if let Some(p) = parent
        && p.kind != "folder"
    {
        return Err(Error::Invalid(
            "only folders can have child mailboxes".into(),
        ));
    }
    let kind = if folder || parent.is_some() {
        label_type::FOLDER
    } else {
        label_type::LABEL
    };
    let label =
        api::create_label(&acc.http, name, kind, parent.map(|p| p.proton_id.as_str())).await?;
    crate::sync::sync_labels(engine, acc).await?;
    engine.notify(&acc.id);
    engine
        .store()
        .mailbox_by_proton(&acc.id, &label.id)?
        .map(|m| m.id)
        .ok_or(Error::NotFound)
}

pub async fn update_mailbox(
    engine: &Engine,
    acc: &Account,
    mb: &MailboxRow,
    name: &str,
    parent: Option<&MailboxRow>,
) -> Result<()> {
    if mb.kind == "system" {
        return Err(Error::Invalid(
            "system mailboxes cannot be renamed or moved".into(),
        ));
    }
    if parent.is_some() && mb.kind != "folder" {
        return Err(Error::Invalid("labels cannot be nested".into()));
    }
    api::update_label(
        &acc.http,
        &mb.proton_id,
        name,
        &mb.color,
        parent.map(|p| p.proton_id.as_str()),
    )
    .await?;
    crate::sync::sync_labels(engine, acc).await?;
    engine.notify(&acc.id);
    Ok(())
}

pub async fn delete_mailbox(engine: &Engine, acc: &Account, mb: &MailboxRow) -> Result<()> {
    if mb.kind == "system" {
        return Err(Error::Invalid("system mailboxes cannot be deleted".into()));
    }
    api::delete_label(&acc.http, &mb.proton_id).await?;
    engine
        .store()
        .delete_mailbox_by_proton(&acc.id, &mb.proton_id)?;
    engine.notify(&acc.id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mb(id: &str, proton: &str, kind: &str) -> MailboxRow {
        MailboxRow {
            id: id.into(),
            proton_id: proton.into(),
            name: id.into(),
            parent_id: None,
            role: None,
            kind: kind.into(),
            sort_order: 0,
            color: String::new(),
        }
    }

    #[test]
    fn folder_exclusivity_is_enforced() {
        let all = vec![
            mb("in", "0", "system"),
            mb("tr", "3", "system"),
            mb("w", "x", "folder"),
            mb("l", "y", "label"),
        ];
        let set = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
        assert!(validate_mailboxes(&all, &set(&["in", "l"])).is_ok());
        assert!(validate_mailboxes(&all, &set(&["in", "w"])).is_err());
        assert!(validate_mailboxes(&all, &set(&["tr", "in"])).is_err());
        assert!(validate_mailboxes(&all, &set(&[])).is_err());
        assert!(validate_mailboxes(&all, &set(&["nope"])).is_err());
    }
}
