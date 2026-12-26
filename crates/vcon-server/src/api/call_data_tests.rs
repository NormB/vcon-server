// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A vCon that holds only the data of a call: who, when, how long and how
//! it ended, with nothing that was said. That is what is left when somebody
//! did not agree and another legal basis covers those fields. It is stored,
//! listed, found, read, masked and erased like any other.

use serde_json::{Value, json};

use super::reveal_routes::{get, stored_as};
use super::tests::pipeline::{Server, server_searching};
use crate::access::Scope;
use crate::search::Settings;

fn uuid(n: u32) -> String {
    format!("01a07da8-c2bb-83e5-b9a2-{n:012x}")
}

/// The cuts: from, to, start and duration; the same with the outcome of a
/// call nobody took; and one number, a start and nothing else.
fn cuts() -> [Value; 4] {
    [
        json!({"vcon": "0.5.0", "uuid": uuid(1), "created_at": "2026-10-23T12:00:00Z",
               "parties": [{"tel": "+15555550100"}, {"tel": "+15555550101"}],
               "sessions": [{"start": "2026-10-23T12:00:00Z", "duration": 61,
                             "parties": [0, 1], "originator": 0}]}),
        json!({"vcon": "0.5.0", "uuid": uuid(2), "created_at": "2026-10-23T12:00:00Z",
               "parties": [{"tel": "+15555550100"}, {"tel": "+15555550102"}],
               "sessions": [{"start": "2026-10-23T12:00:00Z", "duration": 0,
                             "parties": [0, 1], "originator": 0, "dialog": [0]}],
               "dialog": [{"type": "incomplete", "start": "2026-10-23T12:00:00Z",
                           "parties": [0, 1], "disposition": "no-answer"}]}),
        json!({"vcon": "0.5.0", "uuid": uuid(3), "created_at": "2026-10-23T12:00:00Z",
               "parties": [{}, {"tel": "+15555550103"}],
               "sessions": [{"start": "2026-10-23T12:00:00Z", "parties": [0, 1]}]}),
        json!({"vcon": "0.4.0", "uuid": uuid(4), "created_at": "2026-10-23T12:00:00Z",
               "parties": [{"tel": "+15555550100"}, {"tel": "+15555550104"}],
               "dialog": [{"type": "incomplete", "start": "2026-10-23T12:00:00Z",
                           "duration": 0, "parties": [0, 1], "disposition": "busy"}]}),
    ]
}

async fn found(s: &Server, token: &str, text: &str) -> Vec<String> {
    let answer = s
        .client()
        .post(s.url("/vcons/search"))
        .bearer_auth(token)
        .json(&json!({"text": text, "since": "2026-10-23T00:00:00Z",
                      "until": "2026-10-24T00:00:00Z"}))
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 200, "{text}");
    let answer: Value = answer.json().await.expect("JSON");
    let hits = answer["hits"].as_array().expect("hits").iter();
    hits.map(|hit| hit["uuid"].as_str().expect("a uuid").to_owned())
        .collect()
}

#[tokio::test]
async fn a_vcon_of_call_data_alone_is_stored_listed_found_read_and_masked() {
    let s = server_searching(Settings {
        enabled: true,
        ..Settings::default()
    })
    .await;
    let reader = s.key(&[Scope::Read]);
    for cut in cuts() {
        stored_as(&s, "application/vcon", cut.to_string().into_bytes()).await;
    }
    let listed: Value = get(&s, "/vcons", &reader).await.json().await.expect("JSON");
    assert_eq!(
        listed["vcons"].as_array().map(Vec::len),
        Some(4),
        "all four are listed"
    );
    for (n, cut) in (1..).zip(cuts()) {
        let callee = format!("+{}", 15_555_550_100_u64 + u64::from(n));
        assert_eq!(found(&s, &reader, &callee).await, [uuid(n)], "by number");
        let path = format!("/vcons/{}", uuid(n));
        let read: Value = get(&s, &path, &reader).await.json().await.expect("JSON");
        assert_eq!(read, cut, "as it was sent");
        let masked = get(&s, &format!("{path}?view=masked"), &reader).await;
        assert_eq!(masked.status(), 200, "{n}: the masked view");
        let masked = masked.text().await.expect("text");
        assert!(!masked.contains("+1555"), "{n}: no number in it: {masked}");
    }
}

#[tokio::test]
async fn a_party_is_erased_from_a_vcon_of_call_data_alone_and_no_longer_found() {
    let s = server_searching(Settings {
        enabled: true,
        ..Settings::default()
    })
    .await;
    let [cut, ..] = cuts();
    let tag = stored_as(&s, "application/vcon", cut.to_string().into_bytes()).await;
    let answer = s
        .client()
        .post(s.url(&format!("/vcons/{}/erase-party", uuid(1))))
        .bearer_auth(s.key(&[Scope::Delete]))
        .header("if-match", tag)
        .json(&json!({"party": 1, "shared": "erase", "subject": "erase", "times": "coarse"}))
        .send()
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 200, "the erasure is done");
    let done: Value = answer.json().await.expect("JSON");
    assert_eq!(done["erased"]["sessions"], json!([0]), "{done}");
    assert_eq!(done["erased"]["subject"], false, "there was none: {done}");
    let reader = s.key(&[Scope::Read]);
    assert!(
        found(&s, &reader, "+15555550101").await.is_empty(),
        "the erased number is not found"
    );
    assert_eq!(
        found(&s, &reader, "+15555550100").await,
        [uuid(1)],
        "the number of the other call is"
    );
    let path = format!("/vcons/{}", uuid(1));
    let left: Value = get(&s, &path, &reader).await.json().await.expect("JSON");
    assert_eq!(
        left["sessions"],
        json!([{"start": "2026-10-23T00:00:00Z", "duration": 120,
                "parties": [0, 1], "originator": 0}]),
        "the session keeps its day and its minutes"
    );
}
