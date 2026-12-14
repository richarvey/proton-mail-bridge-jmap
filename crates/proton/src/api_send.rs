// SPDX-License-Identifier: AGPL-3.0-or-later
// Portions derived from go-proton-api (MIT, © 2020 James Houlahan): message_send.go,
// message_draft_types.go, message_send_types.go, attachment.go, message_import.go,
// keys.go, contact.go.
//! Drafts, attachments, import, public keys, contacts and sending.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use reqwest::Method;
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::{Error, Result};
use crate::http::ProtonHttp;
use crate::types::{Attachment, MailAddress, Message, null_as_default};

/// Draft actions (go-proton-api `message_draft_types.go:22-30`).
pub mod draft_action {
    pub const REPLY: i64 = 0;
    pub const REPLY_ALL: i64 = 1;
    pub const FORWARD: i64 = 2;
}

/// Encryption schemes (go-proton-api `message_send_types.go:11-20`).
pub mod scheme {
    pub const INTERNAL: i64 = 1;
    pub const CLEAR: i64 = 4;
    pub const PGP_INLINE: i64 = 8;
    pub const PGP_MIME: i64 = 16;
    pub const CLEAR_MIME: i64 = 32;
}

/// Recipient types from the public-key lookup.
pub const RECIPIENT_INTERNAL: i64 = 1;

#[derive(Debug, Clone)]
pub struct DraftReq {
    pub subject: String,
    pub sender: MailAddress,
    pub to: Vec<MailAddress>,
    pub cc: Vec<MailAddress>,
    pub bcc: Vec<MailAddress>,
    /// Armored PGP message, encrypted to the sender address key.
    pub armored_body: String,
    pub mime_type: String,
    pub external_id: Option<String>,
    pub parent_id: Option<String>,
    pub action: i64,
}

pub async fn create_draft(http: &ProtonHttp, req: &DraftReq) -> Result<Message> {
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "Message")]
        message: Message,
    }
    let mut message = json!({
        "Subject": req.subject,
        "Sender": req.sender,
        "ToList": req.to,
        "CCList": req.cc,
        "BCCList": req.bcc,
        "Body": req.armored_body,
        "MIMEType": req.mime_type,
        "Unread": 0,
    });
    if let Some(e) = &req.external_id {
        message["ExternalID"] = json!(e);
    }
    let mut body = json!({ "Message": message, "AttachmentKeyPackets": [], "Action": req.action });
    if let Some(p) = &req.parent_id {
        body["ParentID"] = json!(p);
    }
    let r: R = http
        .call(Method::POST, "/mail/v4/messages", |r| r.json(&body))
        .await?;
    Ok(r.message)
}

pub struct AttachmentUpload<'a> {
    pub message_id: &'a str,
    pub filename: &'a str,
    pub mime_type: &'a str,
    pub disposition: &'a str,
    pub content_id: &'a str,
    pub key_packets: Vec<u8>,
    pub data_packet: Vec<u8>,
    pub signature: Vec<u8>,
}

pub async fn upload_attachment(http: &ProtonHttp, a: &AttachmentUpload<'_>) -> Result<Attachment> {
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "Attachment")]
        attachment: Attachment,
    }
    let blob = |b: &[u8]| -> Result<Part> {
        Part::bytes(b.to_vec())
            .file_name("blob")
            .mime_str("application/octet-stream")
            .map_err(|e| Error::Invalid(e.to_string()))
    };
    // Multipart bodies cannot be cloned, so build the form inside the closure.
    let r: R = http
        .call(Method::POST, "/mail/v4/attachments", |r| {
            let form = (|| -> Result<Form> {
                Ok(Form::new()
                    .text("MessageID", a.message_id.to_owned())
                    .text("Filename", a.filename.to_owned())
                    .text("MIMEType", a.mime_type.to_owned())
                    .text("Disposition", a.disposition.to_owned())
                    .text("ContentID", a.content_id.to_owned())
                    .part("KeyPackets", blob(&a.key_packets)?)
                    .part("DataPacket", blob(&a.data_packet)?)
                    .part("Signature", blob(&a.signature)?))
            })();
            match form {
                Ok(f) => r.multipart(f),
                Err(_) => r,
            }
        })
        .await?;
    Ok(r.attachment)
}

/// Imports one already-encrypted RFC 822 message; returns its Proton id.
pub async fn import_message(
    http: &ProtonHttp,
    address_id: &str,
    label_ids: &[String],
    unread: bool,
    flags: i64,
    encrypted: &[u8],
) -> Result<String> {
    #[derive(Deserialize)]
    struct Item {
        #[serde(rename = "Response")]
        response: ItemRes,
    }
    #[derive(Deserialize)]
    struct ItemRes {
        #[serde(rename = "Code", default)]
        code: i64,
        #[serde(rename = "Error", default)]
        error: Option<String>,
        #[serde(rename = "MessageID", default)]
        message_id: String,
    }
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "Responses", default, deserialize_with = "null_as_default")]
        responses: Vec<Item>,
    }
    let meta = json!({ "0": { "AddressID": address_id, "LabelIDs": label_ids, "Unread": i64::from(unread), "Flags": flags } });
    let mut msg = encrypted.to_vec();
    msg.extend_from_slice(b"\r\n");
    let r: R = http
        .call(Method::POST, "/mail/v4/messages/import", |r| {
            let mut form = Form::new();
            if let Ok(p) = Part::bytes(msg.clone())
                .file_name("0.eml")
                .mime_str("message/rfc822")
            {
                form = form.part("0", p);
            }
            if let Ok(p) = Part::text(meta.to_string()).mime_str("application/json") {
                form = form.part("Metadata", p);
            }
            r.multipart(form)
        })
        .await?;
    let item = r
        .responses
        .into_iter()
        .next()
        .ok_or_else(|| Error::Invalid("empty import response".into()))?;
    if item.response.code != crate::error::code::SUCCESS {
        return Err(Error::Api {
            status: 422,
            code: item.response.code,
            message: item.response.error.unwrap_or_default(),
        });
    }
    Ok(item.response.message_id)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PublicKey {
    #[serde(default)]
    pub flags: i64,
    pub public_key: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PublicKeys {
    #[serde(default, deserialize_with = "null_as_default")]
    pub keys: Vec<PublicKey>,
    #[serde(default)]
    pub recipient_type: i64,
}

/// `GET /core/v4/keys?Email=` (go-proton-api `keys.go:9-22`).
pub async fn get_public_keys(http: &ProtonHttp, email: &str) -> Result<PublicKeys> {
    http.call(Method::GET, "/core/v4/keys", |r| {
        r.query(&[("Email", email)])
    })
    .await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ContactEmail {
    #[serde(rename = "ContactID", default)]
    pub contact_id: String,
    #[serde(default)]
    pub email: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ContactCard {
    #[serde(rename = "Type")]
    pub kind: u8,
    pub data: String,
    #[serde(default)]
    pub signature: Option<String>,
}

pub async fn contact_emails(http: &ProtonHttp, email: &str) -> Result<Vec<ContactEmail>> {
    #[derive(Deserialize)]
    struct R {
        #[serde(
            rename = "ContactEmails",
            default,
            deserialize_with = "null_as_default"
        )]
        contact_emails: Vec<ContactEmail>,
    }
    let r: R = http
        .call(Method::GET, "/contacts/v4/emails", |r| {
            r.query(&[("Email", email), ("Page", "0"), ("PageSize", "50")])
        })
        .await?;
    Ok(r.contact_emails)
}

pub async fn contact_cards(http: &ProtonHttp, contact_id: &str) -> Result<Vec<ContactCard>> {
    #[derive(Deserialize)]
    struct C {
        #[serde(rename = "Cards", default, deserialize_with = "null_as_default")]
        cards: Vec<ContactCard>,
    }
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "Contact")]
        contact: C,
    }
    let path = format!("/contacts/v4/{contact_id}");
    let r: R = http.call(Method::GET, &path, |r| r).await?;
    Ok(r.contact.cards)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct SessionKeyJson {
    pub key: String,
    pub algorithm: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct MessageRecipient {
    #[serde(rename = "Type")]
    pub kind: i64,
    pub signature: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_key_packet: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub attachment_key_packets: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct MessagePackage {
    pub addresses: BTreeMap<String, MessageRecipient>,
    #[serde(rename = "MIMEType")]
    pub mime_type: String,
    #[serde(rename = "Type")]
    pub kind: i64,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_key: Option<SessionKeyJson>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub attachment_keys: BTreeMap<String, SessionKeyJson>,
}

/// `POST /mail/v4/messages/{draftID}` (go-proton-api `message_send.go:75-87`).
pub async fn send_draft(
    http: &ProtonHttp,
    draft_id: &str,
    packages: &[MessagePackage],
) -> Result<Message> {
    #[derive(Deserialize)]
    struct R {
        #[serde(rename = "Sent")]
        sent: Message,
    }
    let path = format!("/mail/v4/messages/{draft_id}");
    let body = json!({ "Packages": packages });
    let r: R = http.call(Method::POST, &path, |r| r.json(&body)).await?;
    Ok(r.sent)
}

#[must_use]
pub fn b64(data: &[u8]) -> String {
    B64.encode(data)
}
