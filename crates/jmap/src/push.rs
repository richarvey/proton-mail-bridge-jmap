// SPDX-License-Identifier: AGPL-3.0-or-later
//! EventSource push (Phase 6).

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

pub async fn eventsource() -> Response {
    (StatusCode::NOT_IMPLEMENTED, "push not implemented yet").into_response()
}
