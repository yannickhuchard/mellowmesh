//! What a hub keeps of a message decides what agents can read back. With
//! the storage rules of a real hub, a project's kick-off, a draft left for
//! a reviewer and a team's room keep their words; other topics keep only
//! their size and sender.

mod common;

use common::{spawn_real_storage_hub, Hub};
use reqwest::Method;
use serde_json::{json, Value};

const WRITER: &str = "agent://yannick/opus";
const REVIEWER: &str = "agent://yannick/sonnet";

async fn post(hub: &Hub, key: &str, from: &str, topic: &str, body: &str) {
    let (s, _) = hub
        .send(
            Method::POST,
            "/publish",
            Some(key),
            false,
            json!({ "id": "", "topic": topic, "from": from,
                    "timestamp": chrono::Utc::now(), "content_type": "text/markdown",
                    "body": body }),
        )
        .await;
    assert!(s < 300, "publish on {topic}: {s}");
}

/// The bodies another agent reads back on `topic`, once the hub wrote them
/// (a real hub writes in the background).
async fn read_back(hub: &Hub, key: &str, topic: &str) -> Vec<String> {
    for _ in 0..40 {
        let (s, v) = hub
            .get(
                &format!("/history?limit=20&pattern={topic}"),
                Some(key),
                false,
            )
            .await;
        assert_eq!(s, 200, "history of {topic}");
        let bodies: Vec<String> = v
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["topic"] == topic)
            .map(|m| m["body"].as_str().unwrap_or("").to_string())
            .collect();
        if !bodies.is_empty() {
            return bodies;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("nothing stored on {topic}");
}

#[tokio::test]
async fn agents_read_what_others_wrote_for_them() {
    let hub = spawn_real_storage_hub(true).await;
    let owner = hub.token(common::OWNER, &["**"], &["**"]);
    let writer = hub.token(WRITER, &["**"], &["**"]);
    let reviewer = hub.token(REVIEWER, &["**"], &["**"]);

    // The owner's kick-off, a draft for the reviewer, a team's room.
    let cases = [
        (
            &owner,
            common::OWNER,
            "_project.launch",
            "Kick-off: six tasks on the board.",
        ),
        (
            &writer,
            WRITER,
            "_artifact.launch-announcement-en",
            "# Awareness\nNetworks that organize themselves.",
        ),
        (
            &writer,
            WRITER,
            "_team.home.chat",
            "Draft is up for review.",
        ),
    ];
    for (key, from, topic, body) in cases {
        post(&hub, key, from, topic, body).await;
        assert_eq!(
            read_back(&hub, &reviewer, topic).await,
            vec![body.to_string()],
            "{topic}"
        );
    }

    // A topic no rule covers still keeps only its size and sender.
    post(&hub, &writer, WRITER, "misc.notes", "private words").await;
    let bodies: Vec<Value> = read_back(&hub, &reviewer, "misc.notes")
        .await
        .into_iter()
        .map(Value::from)
        .collect();
    assert_eq!(bodies, vec![Value::from("Metadata-only: size=13")]);
}
