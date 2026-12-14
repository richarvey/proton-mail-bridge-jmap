// SPDX-License-Identifier: AGPL-3.0-or-later
//! Full-text index over email metadata and decrypted bodies (SQLite FTS5, ADR 0003).

use rusqlite::{Connection, params};

use crate::{Result, Store};

/// Flattens a JSON `[{name, email}]` list into searchable text.
#[must_use]
pub fn address_text(json_lists: &[&str]) -> String {
    let mut out = String::new();
    for j in json_lists {
        if let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(j) {
            for it in items {
                for k in ["name", "email"] {
                    if let Some(s) = it.get(k).and_then(|v| v.as_str()) {
                        out.push_str(s);
                        out.push(' ');
                    }
                }
            }
        }
    }
    out
}

/// (Re)indexes one email. `body` is empty when only metadata is known.
pub(crate) fn index(
    c: &Connection,
    rowid: i64,
    subject: &str,
    addresses: &str,
    body: &str,
) -> Result<()> {
    c.execute("DELETE FROM email_fts WHERE rowid = ?1", [rowid])?;
    c.execute(
        "INSERT INTO email_fts(rowid, subject, addresses, body) VALUES (?1, ?2, ?3, ?4)",
        params![rowid, subject, addresses, body],
    )?;
    c.execute(
        "INSERT INTO fts_indexed(email_rowid, with_body) VALUES (?1, ?2) \
         ON CONFLICT(email_rowid) DO UPDATE SET with_body = excluded.with_body",
        params![rowid, !body.is_empty()],
    )?;
    Ok(())
}

/// Builds an FTS5 query that matches every word of `text` as a literal prefix-free
/// term, optionally restricted to one column. User input never reaches FTS syntax.
#[must_use]
pub fn fts_query(column: Option<&str>, text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split(|ch: char| !ch.is_alphanumeric() && ch != '@' && ch != '.' && ch != '_' && ch != '-')
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{}\"", w.replace('"', "")))
        .collect();
    if terms.is_empty() {
        return None;
    }
    let joined = terms.join(" AND ");
    Some(match column {
        Some(col) => format!("{col} : ({joined})"),
        None => joined,
    })
}

impl Store {
    /// Indexes an email including its body text (called after a body is fetched).
    pub fn index_email_body(
        &self,
        rowid: i64,
        subject: &str,
        addresses: &str,
        body: &str,
    ) -> Result<()> {
        self.with(|c| index(c, rowid, subject, addresses, body))
    }

    /// Emails whose body is not yet in the index, newest first.
    pub fn emails_without_indexed_body(
        &self,
        account: &str,
        limit: usize,
    ) -> Result<Vec<(i64, String)>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT e.rowid_, e.proton_id FROM emails e LEFT JOIN fts_indexed f ON f.email_rowid = e.rowid_ \
                 WHERE e.account_id = ?1 AND COALESCE(f.with_body, 0) = 0 ORDER BY e.received_at DESC LIMIT ?2",
            )?;
            let v = st
                .query_map(params![account, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_query_quotes_terms() {
        assert_eq!(
            fts_query(None, "hello world").as_deref(),
            Some("\"hello\" AND \"world\"")
        );
        assert_eq!(
            fts_query(Some("subject"), "x\"y OR").as_deref(),
            Some("subject : (\"x\" AND \"y\" AND \"OR\")")
        );
        assert_eq!(fts_query(None, "  ;; "), None);
    }

    #[test]
    fn address_text_flattens() {
        let t = address_text(&[r#"[{"name":"Ann","email":"ann@x.org"}]"#]);
        assert!(t.contains("Ann") && t.contains("ann@x.org"));
    }
}
