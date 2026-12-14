// SPDX-License-Identifier: AGPL-3.0-or-later
//! Phase 4: Identity/get and EmailSubmission/set, using aerc's exact flow
//! (upload, Email/import into Drafts, EmailSubmission/set + onSuccessUpdateEmail).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::{Harness, call, emails_in, harness, mailbox};
use pmbj_testkit::{FakeProton, skip};
use serde_json::{Value, json};

async fn upload(h: &Harness, raw: String) -> Value {
    reqwest::Client::new()
        .post(format!("http://{}/jmap/upload/{}", h.addr, h.account_id))
        .bearer_auth(&h.token)
        .header("content-type", "message/rfc822")
        .body(raw)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn aerc_send(h: &Harness, raw: String, rcpts: &[&str]) -> Vec<Value> {
    let a = &h.account_id;
    let drafts = mailbox(h, "drafts").await;
    let sent = mailbox(h, "sent").await;
    let r = call(h, json!([["Identity/get", {"accountId": a}, "i"]])).await;
    let identity = r[0][1]["list"][0]["id"].as_str().unwrap().to_owned();
    let blob = upload(h, raw).await;
    let rcpt: Vec<Value> = rcpts.iter().map(|e| json!({"email": e})).collect();
    call(h, json!([
        ["Email/import", {"accountId": a, "emails": {"aerc": {"blobId": blob["blobId"], "mailboxIds": {drafts.clone(): true}, "keywords": {"$draft": true, "$seen": true}}}}, "0"],
        ["EmailSubmission/set", {"accountId": a,
            "create": {"sub": {"identityId": identity, "emailId": "#aerc", "envelope": {"mailFrom": {"email": h.user.email}, "rcptTo": rcpt}}},
            "onSuccessUpdateEmail": {"#sub": {"keywords/$draft": null, format!("mailboxIds/{sent}"): true, format!("mailboxIds/{drafts}"): null}}
        }, "1"]
    ])).await
}

fn message(from: &str, to: &str, subject: &str, body: &str) -> String {
    format!(
        "From: Sender <{from}>\r\nTo: <{to}>\r\nSubject: {subject}\r\nMessage-ID: <{}@test>\r\n\
         Date: Mon, 14 Dec 2026 10:00:00 +0000\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n",
        rand::random::<u32>()
    )
}

#[tokio::test]
async fn send_internal_and_external() {
    let Some(fake) = FakeProton::from_env() else {
        return skip("send_internal_and_external");
    };
    let fake2 = FakeProton::from_env().unwrap();
    let sender = harness(fake, "snd", 0).await;
    let receiver = harness(fake2, "rcv", 0).await;

    // Internal: delivered by the fake server only for Internal-scheme packages,
    // so arrival proves the package and key packets are right.
    let r = aerc_send(
        &sender,
        message(
            &sender.user.email,
            &receiver.user.email,
            "Hi there",
            "secret hello",
        ),
        &[&receiver.user.email],
    )
    .await;
    assert_eq!(r[0][0], "Email/import", "{r:?}");
    assert!(r[1][1]["created"]["sub"]["id"].is_string(), "{}", r[1][1]);
    assert_eq!(r[2][0], "Email/set", "implicit Email/set expected: {r:?}");
    let sent_box = mailbox(&sender, "sent").await;
    let drafts = mailbox(&sender, "drafts").await;
    let in_sent = emails_in(&sender, &sent_box).await;
    assert_eq!(in_sent.len(), 1);
    assert!(emails_in(&sender, &drafts).await.is_empty());
    let g = call(&sender, json!([["Email/get", {"accountId": sender.account_id, "ids": in_sent, "properties": ["keywords"]}, "g"]])).await;
    assert!(g[0][1]["list"][0]["keywords"].get("$draft").is_none());

    let inbox = mailbox(&receiver, "inbox").await;
    let mut got = Vec::new();
    for _ in 0..50 {
        got = emails_in(&receiver, &inbox).await;
        if !got.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(got.len(), 1, "receiver never got the message");
    let g = call(&receiver, json!([["Email/get", {"accountId": receiver.account_id, "ids": got, "properties": ["subject", "textBody", "bodyValues"], "fetchTextBodyValues": true}, "g"]])).await;
    let e = &g[0][1]["list"][0];
    assert_eq!(e["subject"], "Hi there");
    let pid = e["textBody"][0]["partId"].as_str().unwrap();
    assert!(
        e["bodyValues"][pid]["value"]
            .as_str()
            .unwrap()
            .contains("secret hello")
    );

    // External: the fake server accepts and ignores non-internal packages; the
    // send must still succeed and land in Sent.
    let r = aerc_send(
        &sender,
        message(
            &sender.user.email,
            "someone@example.org",
            "Outside",
            "plain hello",
        ),
        &["someone@example.org"],
    )
    .await;
    assert!(r[1][1]["created"]["sub"]["id"].is_string(), "{}", r[1][1]);
    assert_eq!(emails_in(&sender, &sent_box).await.len(), 2);

    // A recipient not in the headers is refused.
    let r = aerc_send(
        &sender,
        message(&sender.user.email, "a@example.org", "Sneaky", "x"),
        &["b@example.org"],
    )
    .await;
    assert_eq!(
        r[1][1]["notCreated"]["sub"]["type"], "invalidRecipients",
        "{}",
        r[1][1]
    );

    let s = call(
        &sender,
        json!([["EmailSubmission/get", {"accountId": sender.account_id}, "s"]]),
    )
    .await;
    assert_eq!(s[0][1]["list"].as_array().unwrap().len(), 2);
}
