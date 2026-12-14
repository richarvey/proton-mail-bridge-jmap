// SPDX-License-Identifier: AGPL-3.0-or-later
//! MIME → JMAP: EmailBodyPart, bodyValues and `header:` forms (RFC 8621 §4.1).

use mail_parser::{HeaderForm, Message, MessagePart};
use serde_json::{Map, Value, json};

pub const DEFAULT_BODY_PROPERTIES: &[&str] = &[
    "partId",
    "blobId",
    "size",
    "name",
    "type",
    "charset",
    "disposition",
    "cid",
    "language",
    "location",
];

/// Blob id of a part of an email. Parsed back by `blob::download`.
#[must_use]
pub fn part_blob_id(email_id: &str, part_id: u32) -> String {
    format!("p{email_id}.{part_id}")
}

/// Blob id of a whole email.
#[must_use]
pub fn email_blob_id(email_id: &str) -> String {
    format!("m{email_id}")
}

fn content_type(part: &MessagePart<'_>) -> String {
    part.content_type().map_or_else(
        || "text/plain".to_owned(),
        |ct| match ct.subtype() {
            Some(sub) => format!("{}/{}", ct.ctype(), sub).to_ascii_lowercase(),
            None => ct.ctype().to_ascii_lowercase(),
        },
    )
}

fn raw_headers(part_headers: mail_parser::Headers<'_>) -> Value {
    let list: Vec<Value> = part_headers
        .iter()
        .map(|h| json!({ "name": h.raw_name(), "value": String::from_utf8_lossy(h.raw_value()).trim_end_matches(['\r', '\n']) }))
        .collect();
    Value::Array(list)
}

/// One EmailBodyPart with the requested properties.
pub fn part_json(part: &MessagePart<'_>, email_id: Option<&str>, props: &[String]) -> Value {
    let leaf = !part.is_multipart();
    let ty = content_type(part);
    let mut o = Map::new();
    for p in props {
        let v = match p.as_str() {
            "partId" => {
                if leaf {
                    json!(part.id().to_string())
                } else {
                    Value::Null
                }
            }
            "blobId" => match (leaf, email_id) {
                (true, Some(e)) => json!(part_blob_id(e, part.id())),
                _ => Value::Null,
            },
            "size" => json!(if leaf { part.decoded_len() } else { 0 }),
            "headers" => raw_headers(part.headers()),
            "name" => json!(part.attachment_name()),
            "type" => json!(ty),
            "charset" => {
                let cs = part
                    .content_type()
                    .and_then(|c| c.attribute("charset"))
                    .map(str::to_owned);
                match cs {
                    Some(c) => json!(c),
                    None if ty.starts_with("text/") => json!("us-ascii"),
                    None => Value::Null,
                }
            }
            "disposition" => json!(
                part.content_disposition()
                    .map(|d| d.ctype().to_ascii_lowercase())
            ),
            "cid" => json!(
                part.content_id()
                    .map(|c| c.trim().trim_matches(['<', '>']).to_owned())
            ),
            "language" => json!(
                part.content_language()
                    .map(|l| l.iter().map(str::to_owned).collect::<Vec<_>>())
            ),
            "location" => json!(part.content_location()),
            "subParts" => {
                if leaf {
                    Value::Null
                } else {
                    Value::Array(
                        part.children()
                            .map(|c| part_json(&c, email_id, props))
                            .collect(),
                    )
                }
            }
            _ => continue,
        };
        o.insert(p.clone(), v);
    }
    if !leaf && !o.contains_key("subParts") {
        o.insert(
            "subParts".into(),
            Value::Array(
                part.children()
                    .map(|c| part_json(&c, email_id, props))
                    .collect(),
            ),
        );
    }
    Value::Object(o)
}

/// An EmailBodyValue, truncated to `max_bytes` on a character boundary.
#[must_use]
pub fn body_value(part: &MessagePart<'_>, max_bytes: usize) -> Value {
    let (text, problems) = part.text_checked().map_or((String::new(), true), |(t, p)| {
        (t.into_owned(), !p.is_empty())
    });
    let mut value = text;
    let mut truncated = false;
    if max_bytes > 0 && value.len() > max_bytes {
        let mut cut = max_bytes;
        while cut > 0 && !value.is_char_boundary(cut) {
            cut -= 1;
        }
        value.truncate(cut);
        truncated = true;
    }
    json!({ "value": value, "isEncodingProblem": problems, "isTruncated": truncated })
}

fn addresses_json(raw: &[u8]) -> Value {
    let parsed = HeaderForm::Addresses.parse(raw);
    let Some(list) = parsed.value().as_address() else {
        return Value::Null;
    };
    Value::Array(
        list.mailboxes()
            .filter_map(|m| Some(json!({ "name": m.name(), "email": m.address()? })))
            .collect(),
    )
}

fn grouped_json(raw: &[u8]) -> Value {
    let parsed = HeaderForm::Addresses.parse(raw);
    let Some(list) = parsed.value().as_address() else {
        return Value::Null;
    };
    Value::Array(
        list.groups()
            .map(|(name, run)| {
                json!({
                    "name": name,
                    "addresses": run.filter_map(|m| Some(json!({ "name": m.name(), "email": m.address()? }))).collect::<Vec<_>>()
                })
            })
            .collect(),
    )
}

/// Evaluates one `header:Name[:asForm][:all]` property against the message.
#[must_use]
pub fn header_property(msg: &Message<'_>, prop: &str) -> Option<Value> {
    let rest = prop.strip_prefix("header:")?;
    let mut parts: Vec<&str> = rest.split(':').collect();
    let all = parts.last() == Some(&"all");
    if all {
        parts.pop();
    }
    let form = if parts.len() > 1 && parts[parts.len() - 1].starts_with("as") {
        parts.pop()
    } else {
        None
    };
    let name = parts.join(":");
    let values: Vec<Value> = msg
        .headers()
        .iter()
        .filter(|h| h.raw_name().eq_ignore_ascii_case(&name))
        .map(|h| convert(h.raw_value(), form))
        .collect();
    Some(if all {
        Value::Array(values)
    } else {
        values.last().cloned().unwrap_or(Value::Null)
    })
}

fn convert(raw: &[u8], form: Option<&str>) -> Value {
    let text = |f: HeaderForm| f.parse(raw).value().as_text().map(str::to_owned);
    match form {
        None | Some("asRaw") => json!(String::from_utf8_lossy(raw).trim_end_matches(['\r', '\n'])),
        Some("asText") => json!(text(HeaderForm::Text)),
        Some("asAddresses") => addresses_json(raw),
        Some("asGroupedAddresses") => grouped_json(raw),
        Some("asMessageIds") => {
            let p = HeaderForm::MessageIds.parse(raw);
            p.value().as_text_list().map_or(Value::Null, |l| {
                json!(l.iter().map(str::to_owned).collect::<Vec<_>>())
            })
        }
        Some("asDate") => {
            let p = HeaderForm::Date.parse(raw);
            p.value().as_datetime().map_or(Value::Null, |d| {
                json!(crate::util::utc_date(d.to_timestamp()))
            })
        }
        Some("asURLs") => {
            let s = String::from_utf8_lossy(raw);
            let urls: Vec<String> = s
                .split(',')
                .filter_map(|u| {
                    let u = u.trim();
                    u.strip_prefix('<')
                        .and_then(|x| x.strip_suffix('>'))
                        .map(str::to_owned)
                })
                .collect();
            if urls.is_empty() {
                Value::Null
            } else {
                json!(urls)
            }
        }
        Some(_) => Value::Null,
    }
}
