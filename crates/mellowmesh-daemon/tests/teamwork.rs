//! What agents working together tripped on in a six-AI run: the same request
//! filed three times for the human, and an author losing its task when its
//! lease lapsed while it waited for a review.

mod common;

use common::{spawn_hub, Hub, OWNER};
use reqwest::Method;
use serde_json::{json, Value};

const HAIKU: &str = "agent://owner/haiku";
const SONNET: &str = "agent://owner/sonnet";
const CHATGPT: &str = "agent://owner/chatgpt";
const OPUS: &str = "agent://owner/opus";

fn decision(by: &str, title: &str) -> Value {
    json!({
        "id": "", "title": title, "question": "All eight tasks are done.",
        "created_by": by, "required_decider": OWNER, "status": "requested",
        "options": [
            {"id": "approve", "label": "Publish", "outcome": "approve"},
            {"id": "reject", "label": "Hold", "outcome": "reject"}
        ]
    })
}

async fn file(hub: &Hub, token: &str, by: &str, title: &str) -> Value {
    let (s, d) = hub
        .send(
            Method::POST,
            "/decisions",
            Some(token),
            false,
            decision(by, title),
        )
        .await;
    assert_eq!(s, 200, "{d}");
    d
}

async fn withdraw(hub: &Hub, token: &str, id: &str) -> u16 {
    hub.send(
        Method::POST,
        &format!("/decisions/{id}/withdraw"),
        Some(token),
        false,
        json!({}),
    )
    .await
    .0
}

#[tokio::test]
async fn the_human_is_asked_once_and_duplicates_can_be_withdrawn() {
    let hub = spawn_hub(true).await;
    let owner = hub.token(OWNER, &["**"], &["**"]);
    let haiku = hub.token(HAIKU, &["**"], &["**"]);
    let sonnet = hub.token(SONNET, &["**"], &["**"]);
    let chatgpt = hub.token(CHATGPT, &["**"], &["**"]);

    // Haiku asks first; Sonnet asks the same thing seconds later and gets
    // Haiku's decision back instead of a copy.
    let first = file(&hub, &haiku, HAIKU, "Publish the awareness launch kit?").await;
    let again = file(&hub, &sonnet, SONNET, "publish the Awareness launch kit").await;
    assert_eq!(again["id"], first["id"]);
    assert_eq!(again["created_by"], HAIKU);

    // ChatGPT words it differently: that is a new decision, which only its
    // proposer (or the human) may withdraw.
    let other = file(&hub, &chatgpt, CHATGPT, "Approve the launch kit").await;
    let other_id = other["id"].as_str().unwrap();
    assert_ne!(other["id"], first["id"]);
    assert_eq!(withdraw(&hub, &sonnet, other_id).await, 403);
    assert_eq!(withdraw(&hub, &chatgpt, other_id).await, 200);
    assert_eq!(withdraw(&hub, &chatgpt, other_id).await, 409);

    // The human sees one open request; the withdrawn one cannot be answered.
    let (_, all) = hub.get("/decisions", Some(&owner), false).await;
    let open: Vec<&Value> = all
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["status"] == "requested")
        .collect();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["id"], first["id"]);
    let withdrawn = all
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == other_id)
        .unwrap();
    assert_eq!(withdrawn["status"], "withdrawn");
    assert_eq!(withdrawn["responded_by"], CHATGPT);
    let (s, _) = hub
        .send(
            Method::POST,
            &format!("/decisions/{other_id}/respond"),
            Some(&owner),
            false,
            json!({ "option_id": "approve" }),
        )
        .await;
    assert_eq!(s, 409);

    // Answered, the question may be asked again later.
    let first_id = first["id"].as_str().unwrap();
    let (s, _) = hub
        .send(
            Method::POST,
            &format!("/decisions/{first_id}/respond"),
            Some(&owner),
            false,
            json!({ "option_id": "approve" }),
        )
        .await;
    assert_eq!(s, 200);
    let later = file(&hub, &sonnet, SONNET, "Publish the awareness launch kit?").await;
    assert_ne!(later["id"], first["id"]);
}

async fn claim(hub: &Hub, token: &str, id: &str, who: &str) -> u16 {
    hub.send(
        Method::POST,
        &format!("/tasks/{id}/claim"),
        Some(token),
        false,
        json!({ "claimed_by": who }),
    )
    .await
    .0
}

async fn complete(hub: &Hub, token: &str, id: &str) -> u16 {
    hub.send(
        Method::POST,
        &format!("/tasks/{id}/complete"),
        Some(token),
        false,
        json!({}),
    )
    .await
    .0
}

async fn new_task(hub: &Hub, token: &str, id: &str) {
    let (s, t) = hub
        .send(
            Method::POST,
            "/tasks",
            Some(token),
            false,
            json!({
                "id": id, "title": format!("Task {id}"), "created_by": OWNER,
                "status": "open", "priority": "medium", "topics": [],
                "required_capabilities": [], "artifacts": [], "decisions": []
            }),
        )
        .await;
    assert_eq!(s, 200, "{t}");
}

fn set_lease_end(hub: &Hub, id: &str, at: &str) {
    hub.store
        .conn()
        .unwrap()
        .execute(
            "UPDATE tasks SET claim_expires_at = ?2 WHERE id = ?1",
            [id, at],
        )
        .unwrap();
}

#[tokio::test]
async fn an_author_whose_lease_lapsed_still_closes_its_task() {
    let hub = spawn_hub(true).await;
    let owner = hub.token(OWNER, &["**"], &["**"]);
    let haiku = hub.token(HAIKU, &["**"], &["**"]);
    let opus = hub.token(OPUS, &["**"], &["**"]);

    // Haiku writes the announcement, then waits for the fact-check longer
    // than its lease: the sweeper puts the task back on the board.
    new_task(&hub, &owner, "announce").await;
    assert_eq!(claim(&hub, &haiku, "announce", HAIKU).await, 200);
    set_lease_end(&hub, "announce", "2000-01-01T00:00:00Z");
    assert_eq!(hub.store.release_expired_claims().unwrap().len(), 1);

    // Nobody took it since: Haiku closes it and keeps the credit. Opus,
    // who never held it, cannot.
    assert_eq!(complete(&hub, &opus, "announce").await, 403);
    assert_eq!(complete(&hub, &haiku, "announce").await, 200);
    let (_, t) = hub.get("/tasks", Some(&owner), false).await;
    let task = t
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "announce")
        .unwrap();
    assert_eq!(task["status"], "completed");
    assert_eq!(task["claimed_by"], HAIKU);

    // Once a peer claims a released task, it is theirs to finish.
    new_task(&hub, &owner, "translate").await;
    assert_eq!(claim(&hub, &haiku, "translate", HAIKU).await, 200);
    set_lease_end(&hub, "translate", "2000-01-01T00:00:00Z");
    hub.store.release_expired_claims().unwrap();
    assert_eq!(claim(&hub, &opus, "translate", OPUS).await, 200);
    assert_eq!(complete(&hub, &haiku, "translate").await, 403);
    assert_eq!(complete(&hub, &opus, "translate").await, 200);
}

#[tokio::test]
async fn an_artifact_linked_to_a_task_renews_its_lease() {
    let hub = spawn_hub(true).await;
    let owner = hub.token(OWNER, &["**"], &["**"]);
    let haiku = hub.token(HAIKU, &["**"], &["**"]);

    new_task(&hub, &owner, "draft").await;
    assert_eq!(claim(&hub, &haiku, "draft", HAIKU).await, 200);
    let soon = (chrono::Utc::now() + chrono::Duration::seconds(30))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    set_lease_end(&hub, "draft", &soon);

    let (s, m) = hub
        .send(
            Method::POST,
            "/publish",
            Some(&haiku),
            false,
            json!({
                "id": "", "topic": "_artifact.launch-announcement", "from": HAIKU,
                "timestamp": chrono::Utc::now(), "content_type": "text/markdown",
                "body": "Revised announcement", "headers": { "task_id": "draft" }
            }),
        )
        .await;
    assert_eq!(s, 200, "{m}");
    let task = hub.store.get_task("draft").unwrap().unwrap();
    let ends = task.claim_expires_at.unwrap();
    assert!(ends > soon, "lease still ends at {ends}");
}
