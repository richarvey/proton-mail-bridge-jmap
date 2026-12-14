// SPDX-License-Identifier: AGPL-3.0-or-later
//! Email/get and Email/parse (RFC 8621 §4.2, §4.9).

use std::collections::{BTreeSet, HashMap};

use futures::StreamExt;
use mail_parser::{Message, MessageParser};
use pmbj_store::changes::kind;
use pmbj_store::emails::EmailRow;
use serde_json::{Map, Value, json};

use crate::email_parts::{
    DEFAULT_BODY_PROPERTIES, body_value, email_blob_id, header_property, part_json,
};
use crate::envelope::Ctx;
use crate::error::{MResult, MethodError};
use crate::util::{Args, opt_bool, opt_str_list, opt_uint, state, utc_date};

const DEFAULT_PROPERTIES: &[&str] = &[
    "id",
    "blobId",
    "threadId",
    "mailboxIds",
    "keywords",
    "size",
    "receivedAt",
    "messageId",
    "inReplyTo",
    "references",
    "sender",
    "from",
    "to",
    "cc",
    "bcc",
    "replyTo",
    "subject",
    "sentAt",
    "hasAttachment",
    "preview",
    "bodyValues",
    "textBody",
    "htmlBody",
    "attachments",
];

/// Properties answered from metadata alone (no body fetch).
const METADATA_ONLY: &[&str] = &[
    "id",
    "blobId",
    "threadId",
    "mailboxIds",
    "keywords",
    "size",
    "receivedAt",
    "messageId",
    "from",
    "to",
    "cc",
    "bcc",
    "replyTo",
    "subject",
    "hasAttachment",
];

/// JMAP keywords of an email: Proton flags plus locally kept keywords.
#[must_use]
pub fn keywords(e: &EmailRow) -> Map<String, Value> {
    let mut k: BTreeSet<String> = e.local_keywords.clone();
    if !e.unread {
        k.insert("$seen".into());
    }
    if e.starred {
        k.insert("$flagged".into());
    }
    if e.is_draft {
        k.insert("$draft".into());
    }
    if e.replied {
        k.insert("$answered".into());
    }
    if e.forwarded {
        k.insert("$forwarded".into());
    }
    k.into_iter().map(|x| (x, Value::Bool(true))).collect()
}

fn addr(list: &str) -> Value {
    let v: Value = serde_json::from_str(list).unwrap_or(Value::Array(vec![]));
    if v.as_array().is_some_and(Vec::is_empty) {
        Value::Null
    } else {
        v
    }
}

struct BodyOpts {
    body_props: Vec<String>,
    text_values: bool,
    html_values: bool,
    all_values: bool,
    max_bytes: usize,
}

fn metadata_prop(e: &EmailRow, p: &str) -> Option<Value> {
    Some(match p {
        "id" => json!(e.id),
        "blobId" => json!(email_blob_id(&e.id)),
        "threadId" => json!(e.thread_id),
        "mailboxIds" => Value::Object(
            e.mailbox_ids
                .iter()
                .map(|m| (m.clone(), Value::Bool(true)))
                .collect(),
        ),
        "keywords" => Value::Object(keywords(e)),
        "size" => json!(e.size),
        "receivedAt" => json!(utc_date(e.received_at)),
        "messageId" => {
            if e.external_id.is_empty() {
                Value::Null
            } else {
                json!([e.external_id])
            }
        }
        "from" => addr(&e.from),
        "to" => addr(&e.to),
        "cc" => addr(&e.cc),
        "bcc" => addr(&e.bcc),
        "replyTo" => addr(&e.reply_to),
        "subject" => json!(e.subject),
        "hasAttachment" => json!(e.num_attachments > 0),
        _ => return None,
    })
}

/// Builds the body-derived properties of an Email from a parsed message.
fn body_props(
    msg: &Message<'_>,
    email_id: Option<&str>,
    props: &[String],
    o: &BodyOpts,
    out: &mut Map<String, Value>,
) {
    let list = |it: &mut dyn Iterator<Item = mail_parser::MessagePart<'_>>| -> Value {
        Value::Array(it.map(|p| part_json(&p, email_id, &o.body_props)).collect())
    };
    let addr_list = |l: Option<mail_parser::AddressList<'_>>| -> Value {
        l.map_or(Value::Null, |l| {
            Value::Array(
                l.mailboxes()
                    .filter_map(|m| Some(json!({ "name": m.name(), "email": m.address()? })))
                    .collect(),
            )
        })
    };
    let ids = |l: Option<mail_parser::TextList<'_>>| -> Value {
        l.map_or(Value::Null, |l| {
            json!(l.iter().map(str::to_owned).collect::<Vec<_>>())
        })
    };
    for p in props {
        let v = match p.as_str() {
            "messageId" => msg.message_id().map_or(Value::Null, |m| json!([m])),
            "inReplyTo" => ids(msg.in_reply_to()),
            "references" => ids(msg.references()),
            "sender" => addr_list(msg.sender()),
            "from" => addr_list(msg.from()),
            "to" => addr_list(msg.to()),
            "cc" => addr_list(msg.cc()),
            "bcc" => addr_list(msg.bcc()),
            "replyTo" => addr_list(msg.reply_to()),
            "subject" => json!(msg.subject()),
            "sentAt" => msg.date().map_or(Value::Null, |d| json!(d.to_rfc3339())),
            "hasAttachment" => json!(msg.attachments().len() > 0),
            "preview" => json!(msg.body_preview(256).map(|s| s.into_owned()).unwrap_or_default()),
            "headers" => Value::Array(
                msg.headers()
                    .iter()
                    .map(|h| json!({ "name": h.raw_name(), "value": String::from_utf8_lossy(h.raw_value()).trim_end_matches(['\r', '\n']) }))
                    .collect(),
            ),
            "bodyStructure" => part_json(&msg.root_part(), email_id, &o.body_props),
            "textBody" => list(&mut msg.text_body()),
            "htmlBody" => list(&mut msg.html_body()),
            "attachments" => list(&mut msg.attachments()),
            "bodyValues" => {
                let mut bv = Map::new();
                let mut add = |part: mail_parser::MessagePart<'_>| {
                    if part.is_text() || matches!(part.kind(), mail_parser::PartKind::Html) {
                        bv.insert(part.id().to_string(), body_value(&part, o.max_bytes));
                    }
                };
                if o.all_values {
                    msg.parts().filter(|p| !p.is_multipart()).for_each(&mut add);
                } else {
                    if o.text_values {
                        msg.text_body().for_each(&mut add);
                    }
                    if o.html_values {
                        msg.html_body().for_each(&mut add);
                    }
                }
                Value::Object(bv)
            }
            h if h.starts_with("header:") => match header_property(msg, h) {
                Some(v) => v,
                None => continue,
            },
            _ => continue,
        };
        out.insert(p.clone(), v);
    }
}

fn parse_opts(args: &Args) -> MResult<BodyOpts> {
    Ok(BodyOpts {
        body_props: opt_str_list(args, "bodyProperties")?.unwrap_or_else(|| {
            DEFAULT_BODY_PROPERTIES
                .iter()
                .map(|s| (*s).to_owned())
                .collect()
        }),
        text_values: opt_bool(args, "fetchTextBodyValues", false)?,
        html_values: opt_bool(args, "fetchHTMLBodyValues", false)?,
        all_values: opt_bool(args, "fetchAllBodyValues", false)?,
        max_bytes: opt_uint(args, "maxBodyValueBytes")?.unwrap_or(0) as usize,
    })
}

pub async fn get(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let store = ctx.engine.store().clone();
    let st = store.state(&ctx.account_id, kind::EMAIL)?;
    let props: Vec<String> = opt_str_list(&args, "properties")?
        .unwrap_or_else(|| DEFAULT_PROPERTIES.iter().map(|s| (*s).to_owned()).collect());
    let opts = parse_opts(&args)?;
    let ids: Vec<String> = match opt_str_list(&args, "ids")? {
        Some(v) => v.iter().map(|i| ctx.resolve_id(i)).collect(),
        None => store
            .query_emails(&ctx.account_id, None, &[], false)?
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
    };
    if ids.len() > ctx.limits.max_objects_in_get {
        return Err(MethodError::new(
            "requestTooLarge",
            "too many ids; page with Email/query",
        ));
    }
    let mut rows: Vec<EmailRow> = Vec::new();
    let mut not_found = Vec::new();
    for id in ids {
        match store.email(&ctx.account_id, &id)? {
            Some(r) => rows.push(r),
            None => not_found.push(id),
        }
    }
    let needs_body = props
        .iter()
        .any(|p| !METADATA_ONLY.contains(&p.as_str()) && !(p == "preview"))
        || (props.iter().any(|p| p == "preview") && rows.iter().any(|r| r.preview.is_none()));

    let mut bodies: HashMap<String, Vec<u8>> = HashMap::new();
    if needs_body && !rows.is_empty() {
        let account = ctx.engine.account(&ctx.account_id).await.ok();
        let engine = ctx.engine.clone();
        let fetched: Vec<(String, Option<Vec<u8>>)> = futures::stream::iter(rows.iter().cloned())
            .map(|r| {
                let engine = engine.clone();
                let account = account.clone();
                async move {
                    let raw = match engine.store().body(r.rowid) {
                        Ok(Some(b)) => Some(b),
                        _ => match account {
                            Some(a) => pmbj_engine::body::fetch(&engine, &a, &r).await.ok(),
                            None => None,
                        },
                    };
                    (r.id.clone(), raw)
                }
            })
            .buffered(4)
            .collect()
            .await;
        for (id, raw) in fetched {
            if let Some(raw) = raw {
                bodies.insert(id, raw);
            }
        }
    }

    let parser = MessageParser::new();
    let mut list = Vec::new();
    for r in &rows {
        let mut o = Map::new();
        for p in &props {
            if let Some(v) = metadata_prop(r, p) {
                o.insert(p.clone(), v);
            } else if p == "preview"
                && let Some(pv) = &r.preview
            {
                o.insert(p.clone(), json!(pv));
            }
        }
        if let Some(raw) = bodies.get(&r.id)
            && let Some(msg) = parser.parse(&raw[..])
        {
            // Prefer Proton's metadata for addresses and subject; take the rest from MIME.
            let wanted: Vec<String> = props
                .iter()
                .filter(|p| !o.contains_key(*p))
                .cloned()
                .collect();
            body_props(&msg, Some(&r.id), &wanted, &opts, &mut o);
        }
        for p in &props {
            o.entry(p.clone()).or_insert(Value::Null);
        }
        o.insert("id".into(), json!(r.id));
        list.push(Value::Object(o));
    }
    Ok(
        json!({ "accountId": ctx.account_id, "state": state(st), "list": list, "notFound": not_found }),
    )
}

/// Email/parse: parses uploaded blobs (RFC 8621 §4.9).
pub async fn parse(ctx: &mut Ctx, args: Args) -> MResult<Value> {
    let blob_ids = opt_str_list(&args, "blobIds")?
        .ok_or_else(|| MethodError::invalid_arguments("blobIds is required"))?;
    let props: Vec<String> = opt_str_list(&args, "properties")?.unwrap_or_else(|| {
        [
            "messageId",
            "inReplyTo",
            "references",
            "sender",
            "from",
            "to",
            "cc",
            "bcc",
            "replyTo",
            "subject",
            "sentAt",
            "hasAttachment",
            "preview",
            "bodyValues",
            "textBody",
            "htmlBody",
            "attachments",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
    });
    let opts = parse_opts(&args)?;
    let mut parsed = Map::new();
    let mut not_parsable = Vec::new();
    let mut not_found = Vec::new();
    let parser = MessageParser::new();
    for b in blob_ids {
        let data = match crate::blob::download(&ctx.engine, &ctx.account_id, &b).await {
            Ok(Some((d, _))) => d,
            _ => {
                not_found.push(b);
                continue;
            }
        };
        match parser.parse(&data[..]) {
            Some(msg) => {
                let mut o = Map::new();
                body_props(&msg, None, &props, &opts, &mut o);
                if props.iter().any(|p| p == "size") {
                    o.insert("size".into(), json!(data.len()));
                }
                parsed.insert(b, Value::Object(o));
            }
            None => not_parsable.push(b),
        }
    }
    Ok(
        json!({ "accountId": ctx.account_id, "parsed": parsed, "notParsable": not_parsable, "notFound": not_found }),
    )
}
