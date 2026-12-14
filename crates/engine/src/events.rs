// SPDX-License-Identifier: AGPL-3.0-or-later
//! The event loop (Bridge `userevents/service.go`): poll, follow `More`, apply in
//! the order Refresh, User, Address, Label, Message, and store the new event id
//! only after everything applied. Events carry absolute state, so applying one
//! twice (e.g. the echo of our own write) changes nothing.

use std::sync::Arc;
use std::time::Duration;

use pmbj_proton::api;
use pmbj_proton::types::{Event, REFRESH_MAIL, event_action};

use crate::account::Account;
use crate::convert::{email_upsert, user_mailbox};
use crate::{Engine, Error, Result};

/// Sync once, then poll events forever. Never returns unless aborted.
pub async fn run(engine: Arc<Engine>, acc: Arc<Account>) {
    let mut backoff = Duration::from_secs(5);
    loop {
        match crate::sync::initial_sync(&engine, &acc, false).await {
            Ok(()) => break,
            Err(e) => {
                handle_error(&engine, &acc, &e);
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(300));
            }
        }
    }
    loop {
        if let Err(e) = poll(&engine, &acc).await {
            handle_error(&engine, &acc, &e);
        }
        let base = engine.config().poll_interval;
        let jitter =
            Duration::from_millis(rand::random::<u64>() % (base.as_millis() as u64).max(1));
        tokio::time::sleep(base + jitter).await;
    }
}

fn handle_error(engine: &Engine, acc: &Account, e: &Error) {
    match e {
        Error::Proton(pmbj_proton::Error::SessionExpired) => {
            tracing::warn!(account = %acc.id, "Proton session expired; log in again");
            let _ = engine
                .store()
                .set_account_status(&acc.id, "needs_login", &e.to_string());
            acc.stop();
        }
        Error::Proton(pmbj_proton::Error::AppVersionRejected(_)) => {
            tracing::error!(account = %acc.id, error = %e, "stopping account");
            let _ = engine
                .store()
                .set_account_status(&acc.id, "error", &e.to_string());
            acc.stop();
        }
        Error::Proton(p) if p.is_transient() => {
            tracing::debug!(account = %acc.id, error = %e, "transient Proton error; will retry");
        }
        _ => tracing::warn!(account = %acc.id, error = %e, "event processing failed; will retry"),
    }
}

/// Fetches and applies all pending events once.
pub async fn poll(engine: &Engine, acc: &Account) -> Result<()> {
    let store = engine.store();
    let Some(mut since) = store.account(&acc.id)?.event_id else {
        let latest = api::latest_event_id(&acc.http).await?;
        store.set_event_id(&acc.id, &latest)?;
        return Ok(());
    };
    for _ in 0..api::MAX_COLLECTED_EVENTS {
        let ev = api::get_event(&acc.http, &since).await?;
        let more = ev.more;
        let next = ev.event_id.clone();
        if next != since {
            apply(engine, acc, ev).await?;
            store.set_event_id(&acc.id, &next)?;
            engine.notify(&acc.id);
        }
        since = next;
        if !more {
            break;
        }
    }
    Ok(())
}

async fn apply(engine: &Engine, acc: &Account, ev: Event) -> Result<()> {
    if ev.refresh & REFRESH_MAIL != 0 {
        tracing::info!(account = %acc.id, "Proton asked for a refresh; resyncing");
        acc.reload_keys(engine).await?;
        return crate::sync::initial_sync(engine, acc, true).await;
    }
    let _guard = acc.apply_lock.lock().await;
    let store = engine.store();
    if ev.user.is_some() || !ev.addresses.is_empty() {
        acc.reload_keys(engine).await?;
    }
    if !ev.labels.is_empty() {
        let mut changed = false;
        for le in &ev.labels {
            match (le.action, &le.label) {
                (event_action::DELETE, _) => {
                    store.delete_mailbox_by_proton(&acc.id, &le.id)?;
                }
                (_, Some(l)) => {
                    let order = store
                        .mailbox_by_proton(&acc.id, &l.id)?
                        .map_or(i64::from(u16::MAX), |m| m.sort_order - 100);
                    if let Some(m) = user_mailbox(l, order) {
                        store.upsert_mailbox(&acc.id, &m)?;
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if changed {
            tracing::debug!(account = %acc.id, "labels updated from events");
        }
    }
    for me in &ev.messages {
        match (me.action, &me.message) {
            (event_action::DELETE, _) => {
                store.delete_email_by_proton(&acc.id, &me.id)?;
            }
            (_, Some(m)) => {
                store.upsert_email(&acc.id, &email_upsert(m))?;
                if me.action == event_action::UPDATE && (m.is_draft() || m.flags & 2 != 0) {
                    // Drafts and sent messages can change content: drop the cached body.
                    if let Some(row) = store.email_by_proton(&acc.id, &m.id)? {
                        store.with(|c| {
                            c.execute("DELETE FROM bodies WHERE email_rowid = ?1", [row.rowid])?;
                            Ok(())
                        })?;
                    }
                }
            }
            (_, None) => {
                // No metadata attached: fetch it.
                if let Some(m) =
                    api::message_metadata_by_ids(&acc.http, std::slice::from_ref(&me.id))
                        .await?
                        .pop()
                {
                    store.upsert_email(&acc.id, &email_upsert(&m))?;
                }
            }
        }
    }
    Ok(())
}
