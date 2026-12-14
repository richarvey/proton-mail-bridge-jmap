// SPDX-License-Identifier: AGPL-3.0-or-later
//! Phase 3: Email/set, Email/import and Mailbox/set against the fake server.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{call, emails_in, harness, mailbox};
use pmbj_testkit::{FakeProton, sample_message, skip};
use serde_json::json;

#[tokio::test]
async fn keywords_moves_trash_and_destroy() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("keywords_moves_trash_and_destroy");
    };
    let h = harness(fake, "wr", 3).await;
    let inbox = mailbox(&h, "inbox").await;
    let trash = mailbox(&h, "trash").await;
    let ids = emails_in(&h, &inbox).await;
    assert_eq!(ids.len(), 3);
    let a = &h.account_id;

    // Bulk keyword update (fast path) and a local-only keyword.
    let r = call(
        &h,
        json!([
            ["Email/set", {"accountId": a, "update": {
                ids[0].clone(): {"keywords/$seen": true, "keywords/$flagged": true},
                ids[1].clone(): {"keywords/$seen": true, "keywords/$flagged": true},
                ids[2].clone(): {"keywords/$junk": true}
            }}, "s"],
            ["Email/get", {"accountId": a, "ids": ids, "properties": ["keywords"]}, "g"]
        ]),
    )
    .await;
    assert_eq!(
        r[0][1]["updated"].as_object().unwrap().len(),
        3,
        "{}",
        r[0][1]
    );
    let kw = |i: usize| r[1][1]["list"][i]["keywords"].clone();
    assert_eq!(kw(0), json!({"$seen": true, "$flagged": true}));
    assert_eq!(kw(2), json!({"$junk": true}));

    // Create a folder and a label, move into the folder, add the label.
    let r = call(
        &h,
        json!([["Mailbox/set", {"accountId": a, "create": {
        "f": {"name": "Projects", "isFolder": true}, "l": {"name": "Important"}
    }}, "m"]]),
    )
    .await;
    let folder = r[0][1]["created"]["f"]["id"].as_str().unwrap().to_owned();
    let label = r[0][1]["created"]["l"]["id"].as_str().unwrap().to_owned();
    let r = call(
        &h,
        json!([["Email/set", {"accountId": a, "update": {
        ids[0].clone(): {"mailboxIds": {folder.clone(): true, label.clone(): true}}
    }}, "s"]]),
    )
    .await;
    assert!(r[0][1]["updated"].get(&ids[0]).is_some(), "{}", r[0][1]);
    assert_eq!(emails_in(&h, &folder).await, vec![ids[0].clone()]);
    assert_eq!(emails_in(&h, &label).await, vec![ids[0].clone()]);
    assert!(!emails_in(&h, &inbox).await.contains(&ids[0]));

    // Two folders at once is refused.
    let r = call(
        &h,
        json!([["Email/set", {"accountId": a, "update": {
        ids[1].clone(): {"mailboxIds": {folder.clone(): true, inbox.clone(): true}}
    }}, "s"]]),
    )
    .await;
    assert_eq!(r[0][1]["notUpdated"][&ids[1]]["type"], "invalidProperties");

    // Move to Trash (aerc's delete), then destroy for good.
    let r = call(
        &h,
        json!([["Email/set", {"accountId": a, "update": {
        ids[1].clone(): {format!("mailboxIds/{inbox}"): null, format!("mailboxIds/{trash}"): true}
    }}, "s"]]),
    )
    .await;
    assert!(r[0][1]["updated"].get(&ids[1]).is_some(), "{}", r[0][1]);
    assert!(emails_in(&h, &trash).await.contains(&ids[1]));
    let r = call(
        &h,
        json!([["Email/set", {"accountId": a, "destroy": [ids[1].clone()]}, "d"],
                            ["Email/get", {"accountId": a, "ids": [ids[1].clone()]}, "g"]]),
    )
    .await;
    assert_eq!(r[0][1]["destroyed"], json!([ids[1].clone()]));
    assert_eq!(r[1][1]["notFound"], json!([ids[1].clone()]));

    // Rename the label; deleting the non-empty folder needs onDestroyRemoveEmails.
    let r = call(&h, json!([["Mailbox/set", {"accountId": a, "update": {label.clone(): {"name": "VIP"}}, "destroy": [folder.clone()]}, "m"]])).await;
    assert!(r[0][1]["updated"].get(&label).is_some(), "{}", r[0][1]);
    assert_eq!(r[0][1]["notDestroyed"][&folder]["type"], "mailboxHasEmail");
}

#[tokio::test]
async fn drafts_via_import_and_set_create() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("drafts_via_import_and_set_create");
    };
    let h = harness(fake, "dr", 1).await;
    let a = &h.account_id;
    let drafts = mailbox(&h, "drafts").await;

    // aerc-style: upload raw, Email/import into Drafts.
    let raw = sample_message(
        &h.user.email,
        "friend@example.org",
        "Draft one",
        "draft body text",
        "d1@x",
    );
    let res = reqwest::Client::new()
        .post(format!("http://{}/jmap/upload/{a}", h.addr))
        .bearer_auth(&h.token)
        .header("content-type", "message/rfc822")
        .body(raw)
        .send()
        .await
        .unwrap();
    let blob: serde_json::Value = res.json().await.unwrap();
    let r = call(&h, json!([
        ["Email/import", {"accountId": a, "emails": {"x": {"blobId": blob["blobId"], "mailboxIds": {drafts.clone(): true}, "keywords": {"$draft": true, "$seen": true}}}}, "i"],
        ["Email/get", {"accountId": a, "ids": ["#x"], "properties": ["subject", "keywords", "mailboxIds", "to"]}, "g"]
    ])).await;
    assert!(r[0][1]["created"]["x"]["id"].is_string(), "{}", r[0][1]);
    let e = &r[1][1]["list"][0];
    assert_eq!(e["subject"], "Draft one");
    assert_eq!(e["keywords"]["$draft"], true);
    assert_eq!(e["mailboxIds"][&drafts], true);
    assert_eq!(e["to"][0]["email"], "friend@example.org");

    // Email/set create of a draft with an uploaded attachment.
    let res = reqwest::Client::new()
        .post(format!("http://{}/jmap/upload/{a}", h.addr))
        .bearer_auth(&h.token)
        .header("content-type", "text/plain")
        .body("attached file")
        .send()
        .await
        .unwrap();
    let att: serde_json::Value = res.json().await.unwrap();
    let r = call(&h, json!([["Email/set", {"accountId": a, "create": {"c": {
        "mailboxIds": {drafts.clone(): true}, "keywords": {"$draft": true},
        "from": [{"email": h.user.email}], "to": [{"name": "F", "email": "friend@example.org"}],
        "subject": "Draft two",
        "bodyValues": {"1": {"value": "Hello <b>there</b>"}},
        "htmlBody": [{"partId": "1", "type": "text/html"}],
        "attachments": [{"blobId": att["blobId"], "type": "text/plain", "name": "notes.txt"}]
    }}}, "c"],
    ["Email/get", {"accountId": a, "ids": ["#c"], "properties": ["subject", "hasAttachment", "attachments", "htmlBody", "bodyValues"], "fetchHTMLBodyValues": true}, "g"]])).await;
    assert!(r[0][1]["created"]["c"]["id"].is_string(), "{}", r[0][1]);
    let e = &r[1][1]["list"][0];
    assert_eq!(e["subject"], "Draft two");
    assert_eq!(e["attachments"][0]["name"], "notes.txt");
    let html_part = e["htmlBody"][0]["partId"].as_str().unwrap();
    assert!(
        e["bodyValues"][html_part]["value"]
            .as_str()
            .unwrap()
            .contains("<b>there</b>")
    );

    // The draft really exists on Proton: refetching from Proton keeps the attachment.
    let acc = h.engine.account(a).await.unwrap();
    let id = r[0][1]["created"]["c"]["id"].as_str().unwrap();
    let row = h.engine.store().email(a, id).unwrap().unwrap();
    let msg = pmbj_proton::api::get_message(&acc.http, &row.proton_id)
        .await
        .unwrap();
    assert_eq!(msg.attachments.len(), 1);
    assert!(row.is_draft);

    // Import into Inbox (not a draft) uses Proton's import.
    let inbox = mailbox(&h, "inbox").await;
    let raw = sample_message(
        "x@example.org",
        &h.user.email,
        "Imported",
        "imported body",
        "imp@x",
    );
    let res = reqwest::Client::new()
        .post(format!("http://{}/jmap/upload/{a}", h.addr))
        .bearer_auth(&h.token)
        .body(raw)
        .send()
        .await
        .unwrap();
    let blob: serde_json::Value = res.json().await.unwrap();
    let r = call(&h, json!([["Email/import", {"accountId": a, "emails": {"y": {"blobId": blob["blobId"], "mailboxIds": {inbox.clone(): true}, "keywords": {}}}}, "i"]])).await;
    let id = r[0][1]["created"]["y"]["id"].as_str().unwrap().to_owned();
    assert!(emails_in(&h, &inbox).await.contains(&id));
}
