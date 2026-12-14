// SPDX-License-Identifier: AGPL-3.0-or-later
// Portions derived from go-proton-api (MIT, © 2020 James Houlahan): *_types.go.
//! Wire types for the Proton API. Field names follow the API's PascalCase.

use serde::{Deserialize, Deserializer, Serialize};

/// Proton encodes booleans as 0/1 integers (go-proton-api `boolean.go`).
pub fn bool_from_int<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum B {
        I(i64),
        B(bool),
    }
    Ok(match Option::<B>::deserialize(d)? {
        Some(B::I(i)) => i == 1,
        Some(B::B(b)) => b,
        None => false,
    })
}

pub fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct TwoFaInfo {
    #[serde(default)]
    pub enabled: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AuthInfo {
    pub version: u8,
    pub modulus: String,
    pub server_ephemeral: String,
    pub salt: String,
    #[serde(rename = "SRPSession")]
    pub srp_session: String,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Auth {
    #[serde(rename = "UserID", default)]
    pub user_id: String,
    #[serde(rename = "UID", default)]
    pub uid: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub server_proof: String,
    #[serde(rename = "2FA", default)]
    pub two_fa: TwoFaInfo,
    #[serde(default)]
    pub password_mode: i64,
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auth")
            .field("two_fa", &self.two_fa)
            .finish_non_exhaustive()
    }
}

/// A private key as the API returns it (go-proton-api `keyring.go:59-67`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct ApiKey {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(default)]
    pub version: Option<u32>,
    pub private_key: String,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub primary: bool,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub active: bool,
    #[serde(default)]
    pub flags: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct User {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub keys: Vec<ApiKey>,
    #[serde(default)]
    pub used_space: u64,
    #[serde(default)]
    pub max_space: u64,
    #[serde(default)]
    pub max_upload: u64,
}

pub const ADDRESS_STATUS_ENABLED: i64 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Address {
    #[serde(rename = "ID")]
    pub id: String,
    pub email: String,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub send: bool,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub receive: bool,
    #[serde(default)]
    pub status: i64,
    #[serde(default, rename = "Type")]
    pub kind: i64,
    #[serde(default)]
    pub order: i64,
    #[serde(default)]
    pub display_name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub keys: Vec<ApiKey>,
}

impl Address {
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.status == ADDRESS_STATUS_ENABLED
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct KeySalt {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(default)]
    pub key_salt: Option<String>,
}

/// Label types (go-proton-api `label_types.go:83-90`).
pub mod label_type {
    pub const LABEL: i64 = 1;
    pub const CONTACT_GROUP: i64 = 2;
    pub const FOLDER: i64 = 3;
    pub const SYSTEM: i64 = 4;
}

/// System label ids (go-proton-api `label_types.go:8-21`).
pub mod system_label {
    pub const INBOX: &str = "0";
    pub const ALL_DRAFTS: &str = "1";
    pub const ALL_SENT: &str = "2";
    pub const TRASH: &str = "3";
    pub const SPAM: &str = "4";
    pub const ALL_MAIL: &str = "5";
    pub const ARCHIVE: &str = "6";
    pub const SENT: &str = "7";
    pub const DRAFTS: &str = "8";
    pub const OUTBOX: &str = "9";
    pub const STARRED: &str = "10";
    pub const ALL_SCHEDULED: &str = "12";
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct Label {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "ParentID", default, deserialize_with = "null_as_default")]
    pub parent_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub path: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub color: String,
    #[serde(rename = "Type", default)]
    pub kind: i64,
}

/// `{Name, Address}` as Go's `net/mail.Address` marshals it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct MailAddress {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub address: String,
}

/// Message flag bits (go-proton-api `message_types.go:71-107`).
pub mod message_flag {
    pub const RECEIVED: i64 = 1 << 0;
    pub const SENT: i64 = 1 << 1;
    pub const REPLIED: i64 = 1 << 5;
    pub const REPLIED_ALL: i64 = 1 << 6;
    pub const FORWARDED: i64 = 1 << 7;
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct MessageMetadata {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "AddressID", default)]
    pub address_id: String,
    /// Present on the real API (WebClients `interfaces/mail/Message.ts:63`), absent
    /// from go-proton-api's types and fake server.
    #[serde(rename = "ConversationID", default)]
    pub conversation_id: Option<String>,
    #[serde(rename = "LabelIDs", default, deserialize_with = "null_as_default")]
    pub label_ids: Vec<String>,
    #[serde(rename = "ExternalID", default, deserialize_with = "null_as_default")]
    pub external_id: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub sender: Option<MailAddress>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub to_list: Vec<MailAddress>,
    #[serde(rename = "CCList", default, deserialize_with = "null_as_default")]
    pub cc_list: Vec<MailAddress>,
    #[serde(rename = "BCCList", default, deserialize_with = "null_as_default")]
    pub bcc_list: Vec<MailAddress>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reply_tos: Vec<MailAddress>,
    #[serde(default)]
    pub flags: i64,
    #[serde(default)]
    pub time: i64,
    #[serde(default)]
    pub size: i64,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub unread: bool,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub is_replied: bool,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub is_replied_all: bool,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub is_forwarded: bool,
    #[serde(default)]
    pub num_attachments: i64,
}

impl MessageMetadata {
    #[must_use]
    pub fn is_draft(&self) -> bool {
        self.flags & (message_flag::RECEIVED | message_flag::SENT) == 0
    }
    #[must_use]
    pub fn starred(&self) -> bool {
        self.label_ids.iter().any(|l| l == system_label::STARRED)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Attachment {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: i64,
    #[serde(rename = "MIMEType", default)]
    pub mime_type: String,
    #[serde(default)]
    pub disposition: String,
    #[serde(default)]
    pub headers: Option<serde_json::Value>,
    #[serde(default)]
    pub key_packets: String,
    #[serde(default)]
    pub signature: Option<String>,
}

/// A full message: metadata plus encrypted body.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Message {
    #[serde(flatten)]
    pub meta: MessageMetadata,
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub body: String,
    #[serde(rename = "MIMEType", default)]
    pub mime_type: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MailSettings {
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub signature: String,
    #[serde(rename = "DraftMIMEType", default)]
    pub draft_mime_type: String,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub attach_public_key: bool,
    #[serde(default)]
    pub sign: i64,
    #[serde(rename = "PGPScheme", default)]
    pub pgp_scheme: i64,
}

/// Event actions (go-proton-api `event_types.go:91-98`).
pub mod event_action {
    pub const DELETE: i64 = 0;
    pub const CREATE: i64 = 1;
    pub const UPDATE: i64 = 2;
    pub const UPDATE_FLAGS: i64 = 3;
}

pub const REFRESH_MAIL: i64 = 1;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MessageEvent {
    #[serde(rename = "ID")]
    pub id: String,
    pub action: i64,
    #[serde(default)]
    pub message: Option<MessageMetadata>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct LabelEvent {
    #[serde(rename = "ID")]
    pub id: String,
    pub action: i64,
    #[serde(default)]
    pub label: Option<Label>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AddressEvent {
    #[serde(rename = "ID")]
    pub id: String,
    pub action: i64,
    #[serde(default)]
    pub address: Option<Address>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Event {
    #[serde(rename = "EventID")]
    pub event_id: String,
    #[serde(default)]
    pub refresh: i64,
    #[serde(deserialize_with = "bool_from_int", default)]
    pub more: bool,
    #[serde(default)]
    pub user: Option<User>,
    #[serde(default)]
    pub mail_settings: Option<MailSettings>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub messages: Vec<MessageEvent>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub labels: Vec<LabelEvent>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub addresses: Vec<AddressEvent>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MessageGroupCount {
    #[serde(rename = "LabelID")]
    pub label_id: String,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub unread: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metadata_with_int_bools_and_nulls() {
        let j = r#"{"ID":"m1","AddressID":"a","LabelIDs":["0","5"],"ExternalID":null,
            "Subject":"Hi","Sender":{"Name":"A","Address":"a@x"},"ToList":null,"CCList":[],
            "BCCList":[],"ReplyTos":[],"Flags":1,"Time":1700000000,"Size":10,"Unread":1,
            "IsReplied":0,"IsRepliedAll":0,"IsForwarded":1,"NumAttachments":0}"#;
        let m: MessageMetadata = serde_json::from_str(j).unwrap();
        assert!(m.unread && m.is_forwarded && !m.is_draft());
        assert_eq!(m.conversation_id, None);
        assert!(m.to_list.is_empty());
    }

    #[test]
    fn parses_conversation_id_when_present() {
        let j = r#"{"ID":"m1","ConversationID":"c1"}"#;
        let m: MessageMetadata = serde_json::from_str(j).unwrap();
        assert_eq!(m.conversation_id.as_deref(), Some("c1"));
    }
}
