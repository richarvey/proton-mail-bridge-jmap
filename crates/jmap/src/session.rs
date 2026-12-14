// SPDX-License-Identifier: AGPL-3.0-or-later
//! The JMAP Session resource (RFC 8620 §2).

use pmbj_engine::Engine;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{CAP_CORE, CAP_MAIL, CAP_SUBMISSION, Limits};

/// Changes when the account's name or the server's capabilities change.
#[must_use]
pub fn session_state(engine: &Engine, account_id: &str) -> String {
    let email = engine
        .store()
        .account(account_id)
        .map(|a| a.email)
        .unwrap_or_default();
    let h = Sha256::digest(format!("{account_id}|{email}|{}", pmbj_common::APP_VERSION).as_bytes());
    hex::encode(&h[..8])
}

#[must_use]
pub fn session(engine: &Engine, account_id: &str, base: &str, limits: &Limits) -> Value {
    let email = engine
        .store()
        .account(account_id)
        .map(|a| a.email)
        .unwrap_or_default();
    json!({
        "capabilities": {
            CAP_CORE: {
                "maxSizeUpload": limits.max_size_upload,
                "maxConcurrentUpload": 4,
                "maxSizeRequest": limits.max_size_request,
                "maxConcurrentRequests": 8,
                "maxCallsInRequest": limits.max_calls_in_request,
                "maxObjectsInGet": limits.max_objects_in_get,
                "maxObjectsInSet": limits.max_objects_in_set,
                "collationAlgorithms": ["i;ascii-casemap", "i;unicode-casemap"]
            },
            CAP_MAIL: {},
            CAP_SUBMISSION: {}
        },
        "accounts": {
            account_id: {
                "name": email,
                "isPersonal": true,
                "isReadOnly": false,
                "accountCapabilities": {
                    CAP_MAIL: {
                        "maxMailboxesPerEmail": null,
                        "maxMailboxDepth": null,
                        "maxSizeMailboxName": 100,
                        "maxSizeAttachmentsPerEmail": 25_000_000,
                        "emailQuerySortOptions": ["receivedAt", "sentAt", "size", "subject", "from", "to", "hasKeyword"],
                        "mayCreateTopLevelMailbox": true
                    },
                    CAP_SUBMISSION: {
                        "maxDelayedSend": 0,
                        "submissionExtensions": {}
                    }
                }
            }
        },
        "primaryAccounts": { CAP_MAIL: account_id, CAP_SUBMISSION: account_id },
        "username": email,
        "apiUrl": format!("{base}/jmap/api"),
        "downloadUrl": format!("{base}/jmap/download/{{accountId}}/{{blobId}}/{{name}}?type={{type}}"),
        "uploadUrl": format!("{base}/jmap/upload/{{accountId}}"),
        "eventSourceUrl": format!("{base}/jmap/eventsource?types={{types}}&closeafter={{closeafter}}&ping={{ping}}"),
        "state": session_state(engine, account_id),
    })
}
