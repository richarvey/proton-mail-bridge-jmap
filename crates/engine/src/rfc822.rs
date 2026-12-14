// SPDX-License-Identifier: AGPL-3.0-or-later
//! Rebuilds an RFC 5322 message from Proton's stored header, decrypted body and
//! attachments. Proton keeps the original header block (`Header`) and, for
//! non-MIME messages, a single text/plain or text/html body with attachments
//! stored separately; PGP/MIME messages decrypt to a complete MIME entity.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;

/// A decrypted attachment.
pub struct Part {
    pub name: String,
    pub mime_type: String,
    pub disposition: String,
    pub content_id: Option<String>,
    pub data: Vec<u8>,
}

const DROP: &[&str] = &["content-type", "content-transfer-encoding", "mime-version"];

/// Unfolds and filters the original header block, dropping MIME framing fields
/// that we regenerate. Returns CRLF-terminated lines.
fn filtered_header(header: &str) -> String {
    let mut out = String::new();
    let mut keep = true;
    for line in header.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if keep {
                out.push_str(line);
                out.push_str("\r\n");
            }
            continue;
        }
        let name = line
            .split(':')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        keep = !DROP.contains(&name.as_str());
        if keep {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    out
}

fn b64_wrapped(data: &[u8]) -> String {
    let enc = B64.encode(data);
    let mut out = String::with_capacity(enc.len() + enc.len() / 38);
    for chunk in enc.as_bytes().chunks(76) {
        out.push_str(&String::from_utf8_lossy(chunk));
        out.push_str("\r\n");
    }
    out
}

fn quote_param(v: &str) -> String {
    let clean: String = v
        .chars()
        .filter(|c| *c != '"' && *c != '\\' && !c.is_control())
        .collect();
    if clean.is_ascii() {
        format!("\"{clean}\"")
    } else {
        // RFC 2231 encoding for non-ASCII file names.
        let enc: String = clean
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        format!("*=utf-8''{enc}")
    }
}

fn param(name: &str, v: &str) -> String {
    let q = quote_param(v);
    if q.starts_with('*') {
        format!("{name}{q}")
    } else {
        format!("{name}={q}")
    }
}

fn text_part(mime_type: &str, body: &[u8]) -> String {
    format!(
        "Content-Type: {mime_type}; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}",
        b64_wrapped(body)
    )
}

fn attachment_part(p: &Part) -> String {
    let disp = if p.disposition.eq_ignore_ascii_case("inline") {
        "inline"
    } else {
        "attachment"
    };
    let mut s = format!(
        "Content-Type: {}; {}\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: {disp}; {}\r\n",
        if p.mime_type.is_empty() {
            "application/octet-stream"
        } else {
            &p.mime_type
        },
        param("name", &p.name),
        param("filename", &p.name),
    );
    if let Some(cid) = &p.content_id {
        let cid = cid.trim().trim_matches(|c| c == '<' || c == '>');
        if !cid.is_empty() {
            s.push_str(&format!("Content-ID: <{cid}>\r\n"));
        }
    }
    s.push_str("\r\n");
    s.push_str(&b64_wrapped(&p.data));
    s
}

/// Builds the full message.
#[must_use]
pub fn build(header: &str, mime_type: &str, body: &[u8], parts: &[Part]) -> Vec<u8> {
    let mut out = filtered_header(header);
    out.push_str("MIME-Version: 1.0\r\n");
    if mime_type.eq_ignore_ascii_case("multipart/mixed") {
        // The decrypted body is a complete MIME entity (headers + body).
        let mut v = out.into_bytes();
        v.extend_from_slice(body);
        return v;
    }
    let mime = if mime_type.eq_ignore_ascii_case("text/html") {
        "text/html"
    } else {
        "text/plain"
    };
    if parts.is_empty() {
        out.push_str(&text_part(mime, body));
        return out.into_bytes();
    }
    let boundary = format!("pmbj-{}", hex::encode(rand::random::<[u8; 12]>()));
    out.push_str(&format!(
        "Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n"
    ));
    out.push_str(&format!("--{boundary}\r\n{}", text_part(mime, body)));
    for p in parts {
        out.push_str(&format!("--{boundary}\r\n{}", attachment_part(p)));
    }
    out.push_str(&format!("--{boundary}--\r\n"));
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuilds_parseable_message_with_attachment() {
        let header = "From: Ann <ann@x.org>\r\nTo: bob@y.org\r\nSubject: Hi\r\nContent-Type: text/plain\r\n \
                      folded; charset=x\r\nMessage-ID: <1@x.org>\r\n";
        let raw = build(
            header,
            "text/plain",
            "Hello Bob".as_bytes(),
            &[Part {
                name: "café.txt".into(),
                mime_type: "text/plain".into(),
                disposition: "attachment".into(),
                content_id: None,
                data: b"file".to_vec(),
            }],
        );
        let msg = mail_parser::MessageParser::new().parse(&raw[..]).unwrap();
        assert_eq!(msg.subject(), Some("Hi"));
        assert_eq!(
            msg.text_body().next().and_then(|p| p.text()).as_deref(),
            Some("Hello Bob")
        );
        let att = msg.attachments().next().unwrap();
        assert_eq!(att.attachment_name(), Some("café.txt"));
        assert_eq!(att.decoded().as_ref(), b"file");
        let s = String::from_utf8_lossy(&raw);
        assert_eq!(
            s.matches("Content-Type: text/plain\r\n").count(),
            0,
            "original framing dropped"
        );
    }

    #[test]
    fn pgp_mime_body_is_appended() {
        let raw = build(
            "Subject: S\r\n",
            "multipart/mixed",
            b"Content-Type: text/plain\r\n\r\nInner\r\n",
            &[],
        );
        let msg = mail_parser::MessageParser::new().parse(&raw[..]).unwrap();
        assert_eq!(
            msg.text_body()
                .next()
                .and_then(|p| p.text())
                .as_deref()
                .map(str::trim),
            Some("Inner")
        );
    }
}
