// SPDX-License-Identifier: AGPL-3.0-or-later
//! Email/query: filters and sorts compiled to SQL with bound parameters only.

use rusqlite::types::Value;

use crate::search::fts_query;
use crate::{Error, Result, Store};

/// A JMAP FilterCondition (RFC 8621 §4.4.1), already validated.
#[derive(Debug, Clone, Default)]
pub struct Condition {
    pub in_mailbox: Option<String>,
    pub in_mailbox_other_than: Vec<String>,
    pub before: Option<i64>,
    pub after: Option<i64>,
    pub min_size: Option<i64>,
    pub max_size: Option<i64>,
    pub has_keyword: Option<String>,
    pub not_keyword: Option<String>,
    pub has_attachment: Option<bool>,
    pub text: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub cc: Option<String>,
    pub bcc: Option<String>,
    pub subject: Option<String>,
    pub body: Option<String>,
    /// Text the Message-ID header must contain; empty matches any that has one.
    pub message_id: Option<String>,
    pub thread_keyword: Option<(ThreadKw, String)>,
}

#[derive(Debug, Clone, Copy)]
pub enum ThreadKw {
    All,
    Some,
    None,
}

#[derive(Debug, Clone)]
pub enum Filter {
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Vec<Filter>),
    Cond(Box<Condition>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    ReceivedAt,
    Size,
    Subject,
    From,
    To,
    HasKeyword,
}

#[derive(Debug, Clone)]
pub struct Sort {
    pub key: SortKey,
    pub ascending: bool,
    pub keyword: Option<String>,
}

/// SQL expression that is true when email `e` has `keyword`.
fn keyword_sql(kw: &str, params: &mut Vec<Value>) -> String {
    match kw {
        "$seen" => "e.unread = 0".into(),
        "$flagged" => "e.starred = 1".into(),
        "$draft" => "e.is_draft = 1".into(),
        "$forwarded" => "e.forwarded = 1".into(),
        "$answered" => {
            "(e.replied = 1 OR EXISTS (SELECT 1 FROM email_keywords k WHERE k.email_rowid = e.rowid_ AND k.keyword = '$answered'))".into()
        }
        other => {
            params.push(Value::Text(other.to_ascii_lowercase()));
            format!(
                "EXISTS (SELECT 1 FROM email_keywords k WHERE k.email_rowid = e.rowid_ AND k.keyword = ?{})",
                params.len()
            )
        }
    }
}

fn fts(col: Option<&str>, text: &str, params: &mut Vec<Value>) -> String {
    match fts_query(col, text) {
        Some(q) => {
            params.push(Value::Text(q));
            format!(
                "e.rowid_ IN (SELECT rowid FROM email_fts WHERE email_fts MATCH ?{})",
                params.len()
            )
        }
        None => "1".into(),
    }
}

fn cond_sql(c: &Condition, params: &mut Vec<Value>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(m) = &c.in_mailbox {
        params.push(Value::Text(m.clone()));
        parts.push(format!(
            "EXISTS (SELECT 1 FROM email_mailboxes em WHERE em.email_rowid = e.rowid_ AND em.mailbox_id = ?{})",
            params.len()
        ));
    }
    if !c.in_mailbox_other_than.is_empty() {
        let mut ph = Vec::new();
        for m in &c.in_mailbox_other_than {
            params.push(Value::Text(m.clone()));
            ph.push(format!("?{}", params.len()));
        }
        parts.push(format!(
            "EXISTS (SELECT 1 FROM email_mailboxes em WHERE em.email_rowid = e.rowid_ AND em.mailbox_id NOT IN ({}))",
            ph.join(",")
        ));
    }
    let mut num = |col: &str, op: &str, v: Option<i64>, params: &mut Vec<Value>| {
        if let Some(v) = v {
            params.push(Value::Integer(v));
            parts.push(format!("{col} {op} ?{}", params.len()));
        }
    };
    num("e.received_at", "<", c.before, params);
    num("e.received_at", ">=", c.after, params);
    num("e.size", ">=", c.min_size, params);
    num("e.size", "<", c.max_size, params);
    if let Some(k) = &c.has_keyword {
        parts.push(keyword_sql(k, params));
    }
    if let Some(k) = &c.not_keyword {
        parts.push(format!("NOT {}", keyword_sql(k, params)));
    }
    if let Some(h) = c.has_attachment {
        parts.push(if h {
            "e.num_attachments > 0".into()
        } else {
            "e.num_attachments = 0".into()
        });
    }
    if let Some(t) = &c.text {
        parts.push(fts(None, t, params));
    }
    if let Some(t) = &c.subject {
        parts.push(fts(Some("subject"), t, params));
    }
    if let Some(t) = &c.body {
        parts.push(fts(Some("body"), t, params));
    }
    for (col, v) in [
        ("e.sender", &c.from),
        ("e.to_", &c.to),
        ("e.cc", &c.cc),
        ("e.bcc", &c.bcc),
    ] {
        if let Some(v) = v {
            params.push(Value::Text(format!(
                "%{}%",
                v.replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            )));
            parts.push(format!("{col} LIKE ?{} ESCAPE '\\'", params.len()));
        }
    }
    if let Some(text) = &c.message_id {
        let text = text.trim();
        parts.push("e.external_id <> ''".into());
        // Stored without its brackets; with both, it is one whole id.
        if let Some(id) = text.strip_prefix('<').and_then(|t| t.strip_suffix('>')) {
            params.push(Value::Text(id.to_owned()));
            parts.push(format!("e.external_id = ?{}", params.len()));
        } else {
            params.push(Value::Text(text.to_owned()));
            parts.push(format!(
                "instr(lower('<' || e.external_id || '>'), lower(?{})) > 0",
                params.len()
            ));
        }
    }
    if let Some((mode, kw)) = &c.thread_keyword {
        let inner = keyword_sql(kw, params).replace("e.", "t2.");
        let exists = "SELECT 1 FROM emails t2 WHERE t2.account_id = e.account_id AND t2.thread_id = e.thread_id".to_string();
        parts.push(match mode {
            ThreadKw::All => format!("NOT EXISTS ({exists} AND NOT {inner})"),
            ThreadKw::Some => format!("EXISTS ({exists} AND {inner})"),
            ThreadKw::None => format!("NOT EXISTS ({exists} AND {inner})"),
        });
    }
    if parts.is_empty() {
        "1".into()
    } else {
        format!("({})", parts.join(" AND "))
    }
}

fn filter_sql(f: &Filter, params: &mut Vec<Value>) -> String {
    match f {
        Filter::Cond(c) => cond_sql(c, params),
        Filter::And(v) | Filter::Or(v) | Filter::Not(v) => {
            if v.is_empty() {
                return "1".into();
            }
            let inner: Vec<String> = v.iter().map(|x| filter_sql(x, params)).collect();
            match f {
                Filter::And(_) => format!("({})", inner.join(" AND ")),
                Filter::Or(_) => format!("({})", inner.join(" OR ")),
                _ => format!("NOT ({})", inner.join(" OR ")),
            }
        }
    }
}

fn order_sql(sort: &[Sort], params: &mut Vec<Value>) -> String {
    let mut parts = Vec::new();
    for s in sort {
        let dir = if s.ascending { "ASC" } else { "DESC" };
        let expr = match s.key {
            SortKey::ReceivedAt => "e.received_at".to_owned(),
            SortKey::Size => "e.size".to_owned(),
            SortKey::Subject => "e.subject COLLATE NOCASE".to_owned(),
            SortKey::From => "json_extract(e.sender, '$[0].email') COLLATE NOCASE".to_owned(),
            SortKey::To => "json_extract(e.to_, '$[0].email') COLLATE NOCASE".to_owned(),
            SortKey::HasKeyword => keyword_sql(s.keyword.as_deref().unwrap_or(""), params),
        };
        parts.push(format!("{expr} {dir}"));
    }
    if parts.is_empty() {
        parts.push("e.received_at DESC".into());
    }
    parts.push("e.rowid_ DESC".into());
    parts.join(", ")
}

impl Store {
    /// Runs an Email/query and returns `(email id, thread id)` in order.
    pub fn query_emails(
        &self,
        account: &str,
        filter: Option<&Filter>,
        sort: &[Sort],
        collapse_threads: bool,
    ) -> Result<Vec<(String, String)>> {
        let mut params: Vec<Value> = vec![Value::Text(account.to_owned())];
        let wh = filter.map_or_else(|| "1".to_owned(), |f| filter_sql(f, &mut params));
        let order = order_sql(sort, &mut params);
        let sql = format!(
            "SELECT e.id, e.thread_id FROM emails e WHERE e.account_id = ?1 AND {wh} ORDER BY {order}"
        );
        self.with(|c| {
            let mut st = c.prepare(&sql)?;
            let rows = st
                .query_map(rusqlite::params_from_iter(params.iter()), |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect::<rusqlite::Result<Vec<(String, String)>>>()
                .map_err(|e| match e {
                    rusqlite::Error::SqliteFailure(_, Some(m)) if m.contains("fts5") => {
                        Error::Invalid(m)
                    }
                    other => Error::Sqlite(other),
                })?;
            if !collapse_threads {
                return Ok(rows);
            }
            let mut seen = std::collections::HashSet::new();
            Ok(rows
                .into_iter()
                .filter(|(_, t)| seen.insert(t.clone()))
                .collect())
        })
    }
}
