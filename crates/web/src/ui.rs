// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admin UI routes (placeholder; filled in Phase 6).

use std::collections::HashMap;
use std::sync::Mutex;

use axum::Router;
use axum::routing::get;

use crate::WebState;

#[derive(Default)]
pub struct Sessions {
    pub(crate) inner: Mutex<HashMap<String, i64>>,
}

pub fn routes(state: WebState) -> Router {
    Router::new()
        .route("/admin", get(|| async { "admin UI coming soon" }))
        .with_state(state)
}
