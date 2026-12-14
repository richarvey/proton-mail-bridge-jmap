// SPDX-License-Identifier: AGPL-3.0-or-later
//! EventSource push (RFC 8620 §7.3): StateChange events when an account changes.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures::Stream;
use pmbj_store::changes::kind;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;

use crate::util::state;
use crate::{AppState, Authed};

#[derive(Debug, Deserialize)]
pub struct EsQuery {
    #[serde(default)]
    types: Option<String>,
    #[serde(default)]
    closeafter: Option<String>,
    #[serde(default)]
    ping: Option<u64>,
}

fn snapshot(state_: &AppState, account: &str, wanted: &[String]) -> BTreeMap<String, String> {
    let store = state_.engine.store();
    kind::ALL
        .iter()
        .filter(|k| wanted.is_empty() || wanted.iter().any(|w| w == "*" || w == *k))
        .filter_map(|k| {
            store
                .state(account, k)
                .ok()
                .map(|s| ((*k).to_owned(), state(s)))
        })
        .collect()
}

pub async fn eventsource(
    State(st): State<AppState>,
    Authed(account): Authed,
    Query(q): Query<EsQuery>,
) -> Response {
    let wanted: Vec<String> = q
        .types
        .as_deref()
        .unwrap_or("*")
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();
    let close_after_state = q.closeafter.as_deref() == Some("state");
    // RFC 8620: ping is seconds between pings, 0 = none; clamp to a sane range.
    let ping = q.ping.unwrap_or(0);
    let rx = st.engine.subscribe();
    let last = snapshot(&st, &account, &wanted);
    let stream = make_stream(st, account, wanted, last, rx, close_after_state);
    let sse = Sse::new(stream);
    if ping > 0 {
        let secs = ping.clamp(10, 600);
        sse.keep_alive(
            KeepAlive::new().interval(Duration::from_secs(secs)).event(
                Event::default()
                    .event("ping")
                    .data(json!({ "interval": secs }).to_string()),
            ),
        )
        .into_response()
    } else {
        sse.into_response()
    }
}

fn make_stream(
    st: AppState,
    account: String,
    wanted: Vec<String>,
    last: BTreeMap<String, String>,
    rx: tokio::sync::broadcast::Receiver<String>,
    close_after_state: bool,
) -> impl Stream<Item = Result<Event, Infallible>> {
    futures::stream::unfold(
        (st, account, wanted, last, rx, false),
        move |(st, account, wanted, mut last, mut rx, done)| async move {
            if done {
                return None;
            }
            loop {
                match rx.recv().await {
                    Ok(changed) if changed == account => {}
                    Ok(_) => continue,
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return None,
                }
                // Coalesce bursts (a sync page triggers many notifications).
                tokio::time::sleep(Duration::from_millis(250)).await;
                while rx.try_recv().is_ok() {}
                let now = snapshot(&st, &account, &wanted);
                let diff: BTreeMap<String, String> = now
                    .iter()
                    .filter(|(k, v)| last.get(*k) != Some(*v))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if diff.is_empty() {
                    continue;
                }
                last = now;
                let payload =
                    json!({ "@type": "StateChange", "changed": { account.clone(): diff } });
                let ev = Event::default().event("state").data(payload.to_string());
                return Some((Ok(ev), (st, account, wanted, last, rx, close_after_state)));
            }
        },
    )
}
