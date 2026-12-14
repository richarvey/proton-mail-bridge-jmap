// SPDX-License-Identifier: AGPL-3.0-or-later
//! Per-type state counters and the change log behind JMAP `/changes`.

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{Result, Store, now};

/// JMAP data types we track.
pub mod kind {
    pub const MAILBOX: &str = "Mailbox";
    pub const EMAIL: &str = "Email";
    pub const THREAD: &str = "Thread";
    pub const IDENTITY: &str = "Identity";
    pub const SUBMISSION: &str = "EmailSubmission";
    pub const ALL: [&str; 5] = [MAILBOX, EMAIL, THREAD, IDENTITY, SUBMISSION];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Created,
    Updated,
    Destroyed,
}

impl Op {
    fn as_str(self) -> &'static str {
        match self {
            Op::Created => "c",
            Op::Updated => "u",
            Op::Destroyed => "d",
        }
    }
}

/// Result of a `/changes` lookup.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub old_state: i64,
    pub new_state: i64,
    pub has_more: bool,
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub destroyed: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ChangesResult {
    Ok(Changes),
    /// The state is older than the pruned log, or from the future.
    CannotCalculate,
}

/// Records a change and returns the new modseq. Call inside a transaction.
pub fn record(c: &Connection, account: &str, kind: &str, obj: &str, op: Op) -> Result<i64> {
    c.execute(
        "INSERT INTO states(account_id, kind, modseq) VALUES (?1, ?2, 1) \
         ON CONFLICT(account_id, kind) DO UPDATE SET modseq = modseq + 1",
        params![account, kind],
    )?;
    let m: i64 = c.query_row(
        "SELECT modseq FROM states WHERE account_id = ?1 AND kind = ?2",
        params![account, kind],
        |r| r.get(0),
    )?;
    c.execute(
        "INSERT INTO changelog(account_id, kind, modseq, obj_id, op, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![account, kind, m, obj, op.as_str(), now()],
    )?;
    Ok(m)
}

/// Current modseq for a type (0 when nothing has happened yet).
pub fn current(c: &Connection, account: &str, kind: &str) -> Result<i64> {
    Ok(c.query_row(
        "SELECT modseq FROM states WHERE account_id = ?1 AND kind = ?2",
        params![account, kind],
        |r| r.get(0),
    )
    .optional()?
    .unwrap_or(0))
}

/// Computes changes since `since`, collapsing per object as RFC 8620 §5.2 requires.
pub fn since(
    c: &Connection,
    account: &str,
    kind: &str,
    since: i64,
    max: usize,
) -> Result<ChangesResult> {
    let (cur, low): (i64, i64) = c
        .query_row(
            "SELECT modseq, low_water FROM states WHERE account_id = ?1 AND kind = ?2",
            params![account, kind],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or((0, 0));
    if since > cur || since < low {
        return Ok(ChangesResult::CannotCalculate);
    }
    let mut st = c.prepare(
        "SELECT modseq, obj_id, op FROM changelog WHERE account_id = ?1 AND kind = ?2 AND modseq > ?3 ORDER BY modseq",
    )?;
    let rows = st
        .query_map(params![account, kind, since], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // Walk in modseq order; stop once `max` distinct objects are touched, but
    // always finish a modseq so the returned state is consistent.
    let mut first: HashMap<String, String> = HashMap::new();
    let mut last: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut new_state = since;
    let mut has_more = false;
    for (m, id, op) in rows {
        if !first.contains_key(&id) {
            if order.len() >= max {
                has_more = true;
                break;
            }
            order.push(id.clone());
            first.insert(id.clone(), op.clone());
        }
        last.insert(id, op);
        new_state = m;
    }
    if !has_more {
        new_state = cur;
    }

    let mut out = Changes {
        old_state: since,
        new_state,
        has_more,
        ..Default::default()
    };
    let mut seen = BTreeSet::new();
    for id in order {
        if !seen.insert(id.clone()) {
            continue;
        }
        let f = first.get(&id).map(String::as_str).unwrap_or("u");
        let l = last.get(&id).map(String::as_str).unwrap_or("u");
        match (f, l) {
            ("c", "d") => {} // created and destroyed in the window: omit entirely
            ("c", _) => out.created.push(id),
            (_, "d") => out.destroyed.push(id),
            _ => out.updated.push(id),
        }
    }
    Ok(ChangesResult::Ok(out))
}

impl Store {
    pub fn state(&self, account: &str, kind: &str) -> Result<i64> {
        self.with(|c| current(c, account, kind))
    }

    pub fn changes(
        &self,
        account: &str,
        kind: &str,
        since_state: i64,
        max: usize,
    ) -> Result<ChangesResult> {
        self.with(|c| since(c, account, kind, since_state, max))
    }

    /// Drops change-log entries older than `max_age_secs`, raising the low-water mark.
    pub fn prune_changelog(&self, max_age_secs: i64) -> Result<usize> {
        let cutoff = now() - max_age_secs;
        self.tx(|t| {
            t.execute(
                "UPDATE states SET low_water = MAX(low_water, COALESCE((SELECT MAX(modseq) FROM changelog c \
                 WHERE c.account_id = states.account_id AND c.kind = states.kind AND c.at < ?1), low_water))",
                [cutoff],
            )?;
            Ok(t.execute("DELETE FROM changelog WHERE at < ?1", [cutoff])?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::store;

    #[test]
    fn collapses_and_pages() {
        let s = store();
        let a = s.upsert_account("a@x", "u", "").unwrap().id;
        s.tx(|t| {
            record(t, &a, kind::EMAIL, "e1", Op::Created)?;
            record(t, &a, kind::EMAIL, "e2", Op::Created)?;
            Ok(())
        })
        .unwrap();
        let base = s.state(&a, kind::EMAIL).unwrap();
        s.tx(|t| {
            record(t, &a, kind::EMAIL, "e1", Op::Updated)?;
            record(t, &a, kind::EMAIL, "e3", Op::Created)?;
            record(t, &a, kind::EMAIL, "e3", Op::Destroyed)?;
            record(t, &a, kind::EMAIL, "e2", Op::Destroyed)?;
            record(t, &a, kind::EMAIL, "e4", Op::Created)?;
            Ok(())
        })
        .unwrap();
        let ChangesResult::Ok(c) = s.changes(&a, kind::EMAIL, base, 100).unwrap() else {
            panic!("expected changes")
        };
        assert_eq!(c.updated, vec!["e1"]);
        assert_eq!(c.destroyed, vec!["e2"]);
        assert_eq!(c.created, vec!["e4"]);
        assert!(!c.has_more);
        assert_eq!(c.new_state, s.state(&a, kind::EMAIL).unwrap());

        let ChangesResult::Ok(p) = s.changes(&a, kind::EMAIL, base, 1).unwrap() else {
            panic!("expected changes")
        };
        assert!(p.has_more);
        assert_eq!(p.updated, vec!["e1"]);
        assert!(p.new_state < c.new_state);
    }

    #[test]
    fn future_and_pruned_states_cannot_be_calculated() {
        let s = store();
        let a = s.upsert_account("a@x", "u", "").unwrap().id;
        s.tx(|t| record(t, &a, kind::MAILBOX, "m", Op::Created).map(|_| ()))
            .unwrap();
        assert_eq!(
            s.changes(&a, kind::MAILBOX, 99, 10).unwrap(),
            ChangesResult::CannotCalculate
        );
        s.with(|c| {
            c.execute("UPDATE changelog SET at = 0", [])?;
            Ok(())
        })
        .unwrap();
        s.prune_changelog(60).unwrap();
        assert_eq!(
            s.changes(&a, kind::MAILBOX, 0, 10).unwrap(),
            ChangesResult::CannotCalculate
        );
        let cur = s.state(&a, kind::MAILBOX).unwrap();
        assert!(matches!(
            s.changes(&a, kind::MAILBOX, cur, 10).unwrap(),
            ChangesResult::Ok(_)
        ));
    }
}
