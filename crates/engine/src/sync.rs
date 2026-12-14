// SPDX-License-Identifier: AGPL-3.0-or-later
//! Initial sync, following Bridge's stages (`syncservice/handler.go:158-262`):
//! labels, then the event id to resume from, then message metadata newest-first
//! with an `EndID` cursor, checkpointed so an interrupted sync resumes.

use std::collections::HashSet;

use pmbj_proton::api;
use pmbj_proton::types::label_type;

use crate::account::Account;
use crate::convert::{email_upsert, sort_parents_first, system_mailboxes, user_mailbox};
use crate::{Engine, Result};

/// Syncs mailboxes from Proton labels and folders, removing ones that vanished.
pub async fn sync_labels(engine: &Engine, acc: &Account) -> Result<()> {
    let store = engine.store();
    for m in system_mailboxes() {
        store.upsert_mailbox(&acc.id, &m)?;
    }
    let mut labels = api::get_labels(&acc.http, &[label_type::FOLDER, label_type::LABEL]).await?;
    sort_parents_first(&mut labels);
    let mut keep: HashSet<String> = system_mailboxes()
        .into_iter()
        .map(|m| m.proton_id)
        .collect();
    for (i, l) in labels.iter().enumerate() {
        if let Some(m) = user_mailbox(l, i as i64) {
            keep.insert(m.proton_id.clone());
            store.upsert_mailbox(&acc.id, &m)?;
        }
    }
    for m in store.mailboxes(&acc.id)? {
        if !keep.contains(&m.proton_id) {
            store.delete_mailbox_by_proton(&acc.id, &m.proton_id)?;
        }
    }
    Ok(())
}

/// Runs (or resumes) the initial sync. `full` forces a fresh pass and removes
/// local emails that no longer exist on Proton (used after a Refresh event).
pub async fn initial_sync(engine: &Engine, acc: &Account, full: bool) -> Result<()> {
    let _guard = acc.apply_lock.lock().await;
    let store = engine.store();
    let mut a = store.account(&acc.id)?;
    if full {
        store.set_sync_progress(&acc.id, false, false, None)?;
        a = store.account(&acc.id)?;
    }
    if a.sync_labels && a.sync_messages && !full {
        return Ok(());
    }
    tracing::info!(account = %acc.id, full, "starting sync");
    // Remember where events resume before reading anything, so changes made
    // during the sync are replayed afterwards (Bridge `imapservice/service.go:752-767`).
    if a.event_id.is_none() || full {
        let ev = api::latest_event_id(&acc.http).await?;
        store.set_event_id(&acc.id, &ev)?;
    }
    sync_labels(engine, acc).await?;
    store.set_sync_progress(&acc.id, true, false, a.sync_cursor.as_deref())?;
    engine.notify(&acc.id);

    let mut cursor = if full { None } else { a.sync_cursor.clone() };
    let mut seen: HashSet<String> = HashSet::new();
    let mut total = 0usize;
    loop {
        let page = api::message_metadata_page(
            &acc.http,
            engine.config().sync_page_size,
            cursor.as_deref(),
        )
        .await?;
        // With EndID the boundary message is returned again; drop it.
        let fresh: Vec<_> = page
            .into_iter()
            .filter(|m| Some(&m.id) != cursor.as_ref())
            .collect();
        if fresh.is_empty() {
            break;
        }
        for m in &fresh {
            seen.insert(m.id.clone());
            store.upsert_email(&acc.id, &email_upsert(m))?;
        }
        total += fresh.len();
        cursor = fresh.last().map(|m| m.id.clone());
        store.set_sync_progress(&acc.id, true, false, cursor.as_deref())?;
        engine.notify(&acc.id);
        tracing::debug!(account = %acc.id, total, "synced metadata page");
    }
    if full {
        for pid in store.email_proton_ids(&acc.id)? {
            if !seen.contains(&pid) {
                store.delete_email_by_proton(&acc.id, &pid)?;
            }
        }
    }
    store.set_sync_progress(&acc.id, true, true, None)?;
    engine.notify(&acc.id);
    tracing::info!(account = %acc.id, total, "sync complete");
    Ok(())
}
