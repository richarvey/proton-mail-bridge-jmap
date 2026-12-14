// SPDX-License-Identifier: AGPL-3.0-or-later
// Portions derived from go-proton-api (MIT, © 2020 James Houlahan): user.go, address.go,
// salt.go, label.go, message.go, attachment.go, event.go, mail_settings.go.
//! Read and write endpoints, one function per call.

use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use crate::error::Result;
use crate::http::ProtonHttp;
use crate::types::{
    Address, Event, KeySalt, Label, MailSettings, Message, MessageGroupCount, MessageMetadata, User,
};

/// Maximum ids per bulk call and page size (go-proton-api `paging.go:13`).
pub const MAX_PAGE_SIZE: usize = 150;
/// Maximum chained events followed per poll (go-proton-api `event.go:27`).
pub const MAX_COLLECTED_EVENTS: usize = 50;

pub async fn get_user(http: &ProtonHttp) -> Result<User> {
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "User")]
        user: User,
    }
    let r: R = http.call(Method::GET, "/core/v4/users", |r| r).await?;
    Ok(r.user)
}

pub async fn get_addresses(http: &ProtonHttp) -> Result<Vec<Address>> {
    #[derive(Deserialize)]
    struct R {
        #[serde(
            rename = "Addresses",
            default,
            deserialize_with = "crate::types::null_as_default"
        )]
        addresses: Vec<Address>,
    }
    let r: R = http.call(Method::GET, "/core/v4/addresses", |r| r).await?;
    let mut a = r.addresses;
    a.sort_by_key(|x| x.order);
    Ok(a)
}

pub async fn get_salts(http: &ProtonHttp) -> Result<Vec<KeySalt>> {
    #[derive(Deserialize)]
    struct R {
        #[serde(
            rename = "KeySalts",
            default,
            deserialize_with = "crate::types::null_as_default"
        )]
        key_salts: Vec<KeySalt>,
    }
    let r: R = http.call(Method::GET, "/core/v4/keys/salts", |r| r).await?;
    Ok(r.key_salts)
}

/// Labels of the given types (`GET /core/v4/labels?Type=N`, one call per type).
pub async fn get_labels(http: &ProtonHttp, types: &[i64]) -> Result<Vec<Label>> {
    #[derive(Deserialize)]
    struct R {
        #[serde(
            rename = "Labels",
            default,
            deserialize_with = "crate::types::null_as_default"
        )]
        labels: Vec<Label>,
    }
    let mut out = Vec::new();
    for t in types {
        let t = t.to_string();
        let r: R = http
            .call(Method::GET, "/core/v4/labels", |r| {
                r.query(&[("Type", t.as_str())])
            })
            .await?;
        out.extend(r.labels);
    }
    Ok(out)
}

pub async fn create_label(
    http: &ProtonHttp,
    name: &str,
    kind: i64,
    parent_id: Option<&str>,
) -> Result<Label> {
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "Label")]
        label: Label,
    }
    let mut body = json!({ "Name": name, "Color": "#7272a7", "Type": kind });
    if let Some(p) = parent_id {
        body["ParentID"] = json!(p);
    }
    let r: R = http
        .call(Method::POST, "/core/v4/labels", |r| r.json(&body))
        .await?;
    Ok(r.label)
}

pub async fn update_label(
    http: &ProtonHttp,
    id: &str,
    name: &str,
    color: &str,
    parent_id: Option<&str>,
) -> Result<Label> {
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "Label")]
        label: Label,
    }
    let mut body = json!({ "Name": name, "Color": color });
    if let Some(p) = parent_id {
        body["ParentID"] = json!(p);
    }
    let path = format!("/core/v4/labels/{id}");
    let r: R = http.call(Method::PUT, &path, |r| r.json(&body)).await?;
    Ok(r.label)
}

pub async fn delete_label(http: &ProtonHttp, id: &str) -> Result<()> {
    let path = format!("/core/v4/labels/{id}");
    let _: serde_json::Value = http.call(Method::DELETE, &path, |r| r).await?;
    Ok(())
}

/// One page of message metadata, newest first, before `end_id` (keyset paging as
/// Bridge's sync does, `syncservice/stage_metadata.go:165-195`).
pub async fn message_metadata_page(
    http: &ProtonHttp,
    page_size: usize,
    end_id: Option<&str>,
) -> Result<Vec<MessageMetadata>> {
    #[derive(Deserialize)]
    struct R {
        #[serde(
            rename = "Messages",
            default,
            deserialize_with = "crate::types::null_as_default"
        )]
        messages: Vec<MessageMetadata>,
        #[serde(
            rename = "Stale",
            default,
            deserialize_with = "crate::types::bool_from_int"
        )]
        stale: bool,
    }
    let mut body = json!({
        "Desc": 1,
        "Page": 0,
        "PageSize": page_size.min(MAX_PAGE_SIZE),
        "Sort": "ID",
    });
    if let Some(e) = end_id {
        body["EndID"] = json!(e);
    }
    for _ in 0..5 {
        let r: R = http
            .call(Method::POST, "/mail/v4/messages", |r| {
                r.header("X-HTTP-Method-Override", "GET").json(&body)
            })
            .await?;
        if !r.stale {
            return Ok(r.messages);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    Err(crate::Error::Invalid(
        "Proton kept returning a stale message list".into(),
    ))
}

/// Metadata for specific message ids.
pub async fn message_metadata_by_ids(
    http: &ProtonHttp,
    ids: &[String],
) -> Result<Vec<MessageMetadata>> {
    #[derive(Deserialize)]
    struct R {
        #[serde(
            rename = "Messages",
            default,
            deserialize_with = "crate::types::null_as_default"
        )]
        messages: Vec<MessageMetadata>,
    }
    let mut out = Vec::new();
    for chunk in ids.chunks(MAX_PAGE_SIZE) {
        let body =
            json!({ "ID": chunk, "Page": 0, "PageSize": chunk.len(), "Desc": 1, "Sort": "ID" });
        let r: R = http
            .call(Method::POST, "/mail/v4/messages", |r| {
                r.header("X-HTTP-Method-Override", "GET").json(&body)
            })
            .await?;
        out.extend(r.messages);
    }
    Ok(out)
}

pub async fn get_message(http: &ProtonHttp, id: &str) -> Result<Message> {
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "Message")]
        message: Message,
    }
    let path = format!("/mail/v4/messages/{id}");
    let r: R = http.call(Method::GET, &path, |r| r).await?;
    Ok(r.message)
}

pub async fn message_counts(http: &ProtonHttp) -> Result<Vec<MessageGroupCount>> {
    #[derive(Deserialize)]
    struct R {
        #[serde(
            rename = "Counts",
            default,
            deserialize_with = "crate::types::null_as_default"
        )]
        counts: Vec<MessageGroupCount>,
    }
    let r: R = http
        .call(Method::GET, "/mail/v4/messages/count", |r| r)
        .await?;
    Ok(r.counts)
}

/// Encrypted data packet of an attachment (decrypt with its key packets).
pub async fn get_attachment(http: &ProtonHttp, id: &str) -> Result<Vec<u8>> {
    let path = format!("/mail/v4/attachments/{id}");
    http.call_bytes(Method::GET, &path, |r| r).await
}

pub async fn get_mail_settings(http: &ProtonHttp) -> Result<MailSettings> {
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "MailSettings")]
        mail_settings: MailSettings,
    }
    let r: R = http.call(Method::GET, "/mail/v4/settings", |r| r).await?;
    Ok(r.mail_settings)
}

pub async fn latest_event_id(http: &ProtonHttp) -> Result<String> {
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "EventID")]
        event_id: String,
    }
    let r: R = http
        .call(Method::GET, "/core/v4/events/latest", |r| r)
        .await?;
    Ok(r.event_id)
}

/// One event page since `event_id`. Callers loop while `more` is set.
pub async fn get_event(http: &ProtonHttp, event_id: &str) -> Result<Event> {
    let path = format!("/core/v4/events/{event_id}");
    http.call(Method::GET, &path, |r| r).await
}

async fn put_ids(http: &ProtonHttp, path: &str, ids: &[String]) -> Result<()> {
    for chunk in ids.chunks(MAX_PAGE_SIZE) {
        let body = json!({ "IDs": chunk });
        let _: serde_json::Value = http.call(Method::PUT, path, |r| r.json(&body)).await?;
    }
    Ok(())
}

pub async fn mark_read(http: &ProtonHttp, ids: &[String]) -> Result<()> {
    put_ids(http, "/mail/v4/messages/read", ids).await
}

pub async fn mark_unread(http: &ProtonHttp, ids: &[String]) -> Result<()> {
    put_ids(http, "/mail/v4/messages/unread", ids).await
}

pub async fn mark_forwarded(http: &ProtonHttp, ids: &[String]) -> Result<()> {
    put_ids(http, "/mail/v4/messages/forward", ids).await
}

pub async fn mark_unforwarded(http: &ProtonHttp, ids: &[String]) -> Result<()> {
    put_ids(http, "/mail/v4/messages/unforward", ids).await
}

/// Permanently deletes messages.
pub async fn delete_messages(http: &ProtonHttp, ids: &[String]) -> Result<()> {
    put_ids(http, "/mail/v4/messages/delete", ids).await
}

#[derive(Debug, Deserialize)]
struct LabelRes {
    #[serde(
        rename = "Responses",
        default,
        deserialize_with = "crate::types::null_as_default"
    )]
    responses: Vec<LabelItemRes>,
    #[serde(rename = "UndoToken", default)]
    undo_token: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct LabelItemRes {
    #[serde(rename = "ID", default)]
    id: String,
    #[serde(rename = "Response")]
    response: ItemResponse,
}

#[derive(Debug, Deserialize)]
struct ItemResponse {
    #[serde(rename = "Code", default)]
    code: i64,
    #[serde(rename = "Error", default)]
    error: Option<String>,
}

async fn label_call(http: &ProtonHttp, path: &str, label_id: &str, ids: &[String]) -> Result<()> {
    let mut undo = Vec::new();
    for chunk in ids.chunks(MAX_PAGE_SIZE) {
        let body = json!({ "LabelID": label_id, "IDs": chunk });
        // The fake server answers with an empty body; the real API with Responses.
        let r: LabelRes = http
            .call::<Option<LabelRes>, _>(Method::PUT, path, |r| r.json(&body))
            .await?
            .unwrap_or(LabelRes {
                responses: Vec::new(),
                undo_token: None,
            });
        if let Some(t) = r.undo_token {
            undo.push(t);
        }
        if let Some(bad) = r
            .responses
            .iter()
            .find(|x| x.response.code != crate::error::code::SUCCESS)
        {
            // Undo the chunks that did succeed (go-proton-api `message.go:181-246`).
            // The body is the token object itself (go-proton-api `undo.go`).
            for t in &undo {
                let _: Result<serde_json::Value> = http
                    .call(Method::POST, "/mail/v4/undoactions", |r| r.json(t))
                    .await;
            }
            return Err(crate::Error::Api {
                status: 422,
                code: bad.response.code,
                message: format!(
                    "{} (message {})",
                    bad.response.error.clone().unwrap_or_default(),
                    bad.id
                ),
            });
        }
    }
    Ok(())
}

pub async fn label_messages(http: &ProtonHttp, label_id: &str, ids: &[String]) -> Result<()> {
    label_call(http, "/mail/v4/messages/label", label_id, ids).await
}

pub async fn unlabel_messages(http: &ProtonHttp, label_id: &str, ids: &[String]) -> Result<()> {
    label_call(http, "/mail/v4/messages/unlabel", label_id, ids).await
}
