// SPDX-License-Identifier: AGPL-3.0-or-later
//! JMAP server: session, API endpoint, blob upload/download and push.

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pmbj_engine::Engine;
use serde::Deserialize;
use serde_json::{Value, json};

pub mod blob;
pub mod email_get;
pub mod email_parts;
pub mod email_query;
pub mod email_set;
pub mod envelope;
pub mod error;
pub mod mailbox;
pub mod mailbox_set;
pub mod methods;
pub mod misc;
pub mod push;
pub mod session;
pub mod submission;
mod submission_query;
pub mod util;

pub const CAP_CORE: &str = "urn:ietf:params:jmap:core";
pub const CAP_MAIL: &str = "urn:ietf:params:jmap:mail";
pub const CAP_SUBMISSION: &str = "urn:ietf:params:jmap:submission";

/// Limits advertised in the session object and enforced.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_size_upload: usize,
    pub max_size_request: usize,
    pub max_calls_in_request: usize,
    pub max_objects_in_get: usize,
    pub max_objects_in_set: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_size_upload: 25_000_000,
            max_size_request: 10_000_000,
            max_calls_in_request: 64,
            max_objects_in_get: 1000,
            max_objects_in_set: 500,
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub engine: Arc<Engine>,
    pub limits: Limits,
    /// Public base URL (e.g. `https://mail.example.org`); derived from the
    /// request's Host header when `None`.
    pub public_url: Option<String>,
    /// Whether this server speaks TLS (for deriving URLs).
    pub tls: bool,
}

/// The account a valid bearer token grants access to.
pub struct Authed(pub String);

impl FromRequestParts<AppState> for Authed {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let unauthorized = || {
            let mut r = (StatusCode::UNAUTHORIZED, "valid bearer token required").into_response();
            r.headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            r
        };
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                v.strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("bearer "))
            })
            .map(str::trim)
            .ok_or_else(unauthorized)?;
        let store = state.engine.store().clone();
        let token = token.to_owned();
        let account = tokio::task::spawn_blocking(move || store.verify_token(&token))
            .await
            .map_err(|_| unauthorized())?
            .map_err(|_| unauthorized())?
            .ok_or_else(unauthorized)?;
        Ok(Self(account))
    }
}

fn base_url(state: &AppState, uri: &axum::http::Uri, headers: &HeaderMap) -> String {
    if let Some(u) = &state.public_url {
        return u.trim_end_matches('/').to_owned();
    }
    // HTTP/2 carries host and port in the :authority pseudo-header (the URI),
    // HTTP/1.1 in Host.
    let host = uri
        .authority()
        .map(|a| a.as_str().to_owned())
        .or_else(|| {
            headers
                .get(header::HOST)
                .and_then(|h| h.to_str().ok())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "localhost".to_owned());
    format!("{}://{host}", if state.tls { "https" } else { "http" })
}

async fn session_handler(
    State(state): State<AppState>,
    Authed(account): Authed,
    uri: axum::http::Uri,
    headers: HeaderMap,
) -> Response {
    let base = base_url(&state, &uri, &headers);
    let body = session::session(&state.engine, &account, &base, &state.limits);
    json_response(StatusCode::OK, &body)
}

fn json_response(status: StatusCode, v: &Value) -> Response {
    let mut r = (status, v.to_string()).into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    r.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store"),
    );
    r
}

async fn api_handler(
    State(state): State<AppState>,
    Authed(account): Authed,
    body: Bytes,
) -> Response {
    let Ok(parsed) = serde_json::from_slice::<Value>(&body) else {
        let p = envelope::Problem {
            kind: "notJSON",
            detail: "request body is not JSON".into(),
            limit: None,
        };
        return json_response(StatusCode::BAD_REQUEST, &p.to_json());
    };
    match envelope::process(state.engine.clone(), account, state.limits, parsed).await {
        Ok(v) => json_response(StatusCode::OK, &v),
        Err(p) => json_response(StatusCode::BAD_REQUEST, &p.to_json()),
    }
}

#[derive(Deserialize)]
struct DownloadQuery {
    #[serde(rename = "type")]
    content_type: Option<String>,
}

async fn download_handler(
    State(state): State<AppState>,
    Authed(account): Authed,
    Path((account_id, blob_id, name)): Path<(String, String, String)>,
    Query(q): Query<DownloadQuery>,
) -> Response {
    if account_id != account {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    match blob::download(&state.engine, &account, &blob_id).await {
        Ok(Some((data, detected))) => {
            let ct = q.content_type.filter(|t| !t.is_empty()).unwrap_or(detected);
            let mut r = data.into_response();
            if let Ok(v) = HeaderValue::from_str(&ct) {
                r.headers_mut().insert(header::CONTENT_TYPE, v);
            }
            let safe: String = name
                .chars()
                .filter(|c| !c.is_control() && *c != '"' && *c != '\\')
                .collect();
            if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{safe}\"")) {
                r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
            }
            r.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, immutable, max-age=31536000"),
            );
            r.headers_mut().insert(
                "x-content-type-options",
                HeaderValue::from_static("nosniff"),
            );
            r
        }
        Ok(None) => (StatusCode::NOT_FOUND, "not found").into_response(),
        Err(e) => {
            tracing::warn!(error = ?e, "blob download failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "could not fetch the blob from Proton",
            )
                .into_response()
        }
    }
}

async fn upload_handler(
    State(state): State<AppState>,
    Authed(account): Authed,
    Path(account_id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if account_id != account {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_owned();
    match state.engine.store().put_upload(&account, &ct, &body) {
        Ok(id) => json_response(
            StatusCode::CREATED,
            &json!({ "accountId": account, "blobId": id, "type": ct, "size": body.len() }),
        ),
        Err(e) => {
            tracing::error!(error = %e, "upload failed");
            (StatusCode::INTERNAL_SERVER_ERROR, "upload failed").into_response()
        }
    }
}

/// The JMAP routes. `/.well-known/jmap` answers directly (RFC 8620 §2.2 allows it).
pub fn router(state: AppState) -> Router {
    let upload_limit = state.limits.max_size_upload;
    let request_limit = state.limits.max_size_request;
    Router::new()
        .route("/.well-known/jmap", get(session_handler))
        .route("/jmap/session", get(session_handler))
        .route(
            "/jmap/api",
            post(api_handler).layer(DefaultBodyLimit::max(request_limit)),
        )
        .route(
            "/jmap/download/{account_id}/{blob_id}/{name}",
            get(download_handler),
        )
        .route(
            "/jmap/upload/{account_id}",
            post(upload_handler).layer(DefaultBodyLimit::max(upload_limit)),
        )
        .route("/jmap/eventsource", get(push::eventsource))
        .with_state(state)
}
