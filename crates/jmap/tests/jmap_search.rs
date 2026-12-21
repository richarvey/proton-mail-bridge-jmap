// SPDX-License-Identifier: AGPL-3.0-or-later
//! Phase 5: local full-text search and SearchSnippet/get.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::{call, harness_with};
use pmbj_testkit::{FakeProton, skip};
use serde_json::json;

#[tokio::test]
async fn search_filters_and_snippets() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("search_filters_and_snippets");
    };
    // Background indexing on, so bodies become searchable without a client fetch.
    let h = harness_with(fake, "se", 4, true).await;
    let a = &h.account_id;
    let q = |filter: serde_json::Value| json!([["Email/query", {"accountId": a, "filter": filter}, "q"]]);

    // Metadata is searchable at once: subject and sender.
    let r = call(&h, q(json!({"subject": "Hello 2"}))).await;
    assert_eq!(r[0][1]["ids"].as_array().unwrap().len(), 1, "{}", r[0][1]);
    let r = call(&h, q(json!({"from": "bob@example.org"}))).await;
    assert_eq!(r[0][1]["ids"].as_array().unwrap().len(), 4);

    // Bodies appear once the background indexer has fetched them.
    let mut hits = 0;
    for _ in 0..100 {
        let r = call(&h, q(json!({"body": "number"}))).await;
        hits = r[0][1]["ids"].as_array().unwrap().len();
        if hits == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(hits, 4, "background indexing never covered every body");
    let r = call(&h, q(json!({"body": "number 3"}))).await;
    assert_eq!(r[0][1]["ids"].as_array().unwrap().len(), 1);

    // Operators and text over all fields.
    let r = call(&h, q(json!({"operator": "AND", "conditions": [{"text": "number"}, {"operator": "NOT", "conditions": [{"subject": "Hello 0"}]}]}))).await;
    assert_eq!(r[0][1]["ids"].as_array().unwrap().len(), 3, "{}", r[0][1]);

    // Snippets highlight matches and escape HTML.
    let r = call(&h, json!([
        ["Email/query", {"accountId": a, "filter": {"text": "number 3"}}, "q"],
        ["SearchSnippet/get", {"accountId": a, "filter": {"text": "number 3"}, "#emailIds": {"resultOf": "q", "name": "Email/query", "path": "/ids"}}, "s"]
    ])).await;
    let snip = &r[1][1]["list"][0];
    assert!(
        snip["preview"]
            .as_str()
            .unwrap()
            .contains("<mark>number</mark>"),
        "{snip}"
    );
    assert_eq!(snip["subject"], json!("Hello <mark>3</mark>"));

    // FTS syntax in user input is inert.
    let r = call(&h, q(json!({"text": "\"unbalanced OR NEAR( *"}))).await;
    assert_eq!(r[0][0], "Email/query", "{r:?}");
}
