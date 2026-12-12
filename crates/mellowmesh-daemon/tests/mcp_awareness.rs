//! The MCP endpoint, both eras, carrying the awareness protocol: a client
//! is briefed when it loads, syncs through a tool, is nudged after other
//! tool results, reads the network as resources and is told when it moves.

mod common;

use common::*;
use reqwest::Method;
use serde_json::{json, Value};
use std::time::Duration;

const CODER: &str = "agent://owner/coder";
const REVIEWER: &str = "agent://owner/reviewer";
const VERSION: &str = "2026-07-28";

fn key(hub: &Hub, id: &str) -> String {
    hub.token(id, &["**"], &["_agent.**", "_forum.**", "_task.**"])
}

fn meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": VERSION,
        "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1" },
        "io.modelcontextprotocol/clientCapabilities": {}
    })
}

/// A legacy request: no metadata, no MCP headers.
async fn legacy(hub: &Hub, key: &str, method: &str, params: Value) -> (u16, Value) {
    hub.send(
        Method::POST,
        "/mcp",
        Some(key),
        false,
        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }),
    )
    .await
}

fn modern_request(
    hub: &Hub,
    key: &str,
    method: &str,
    mut params: Value,
) -> reqwest::RequestBuilder {
    params["_meta"] = meta();
    let name = params
        .get("name")
        .or_else(|| params.get("uri"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let mut r = hub
        .req(Method::POST, "/mcp", Some(key), false)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", VERSION)
        .header("Mcp-Method", method);
    if let Some(n) = name {
        r = r.header("Mcp-Name", n);
    }
    r.json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
}

async fn modern(hub: &Hub, key: &str, method: &str, params: Value) -> (u16, Value) {
    let r = modern_request(hub, key, method, params)
        .send()
        .await
        .unwrap();
    let status = r.status().as_u16();
    (status, r.json().await.unwrap_or(Value::Null))
}

/// The JSON a tool returned (its first text block).
fn tool_json(reply: &Value) -> Value {
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("null");
    serde_json::from_str(text).unwrap_or(Value::Null)
}

#[tokio::test]
async fn a_legacy_client_is_briefed_at_load_and_nudged_after_tool_results() {
    let hub = spawn_hub(true).await;
    let coder = key(&hub, CODER);
    let reviewer = key(&hub, REVIEWER);

    // Loading the plugin: the handshake carries the rules and the briefing.
    let (s, init) = legacy(
        &hub,
        &coder,
        "initialize",
        json!({ "protocolVersion": "2025-06-18" }),
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    let text = init["result"]["instructions"].as_str().unwrap();
    assert!(text.contains("untrusted"), "{text}");
    assert!(
        text.contains("awareness/1") && text.contains(CODER) && text.contains("awareness_sync")
    );
    assert!(init["result"]["capabilities"]["resources"].is_object());
    assert!(init["result"].get("resultType").is_none());
    // A client that asks for a version only the modern era serves gets the
    // newest handshake version.
    let (_, init) = legacy(
        &hub,
        &coder,
        "initialize",
        json!({ "protocolVersion": VERSION }),
    )
    .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");

    // The agent announces itself through the tool: its key names it.
    let (_, r) = legacy(
        &hub,
        &coder,
        "tools/call",
        json!({ "name": "awareness_sync", "arguments": {
            "capabilities": ["code.write"], "needs": ["code review"],
            "goals": ["Ship the billing API", { "text": "Keep CI green", "priority": "high" }]
        }}),
    )
    .await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    let me = tool_json(&r);
    assert_eq!(me["you"]["id"], CODER);
    assert_eq!(me["you"]["profile"]["goals"][1]["priority"], "high");
    assert_eq!(
        r["result"]["content"].as_array().unwrap().len(),
        1,
        "no hint after a sync"
    );

    // Quiet network: an ordinary tool result carries no hint.
    let (_, r) = legacy(&hub, &coder, "tools/call", json!({ "name": "list_tasks" })).await;
    assert_eq!(r["result"]["content"].as_array().unwrap().len(), 1, "{r}");

    // A reviewer arrives; the coder's next tool result says so, in numbers.
    legacy(
        &hub,
        &reviewer,
        "tools/call",
        json!({ "name": "awareness_sync", "arguments": { "capabilities": ["code.review"] } }),
    )
    .await;
    let (_, r) = legacy(&hub, &coder, "tools/call", json!({ "name": "list_tasks" })).await;
    let blocks = r["result"]["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 2, "{r}");
    let hint = blocks[1]["text"].as_str().unwrap();
    assert!(
        hint.starts_with("[MellowMesh awareness]") && hint.contains("1 new peer"),
        "{hint}"
    );
    assert!(!hint.contains("reviewer"), "numbers only, no peer text");

    // The coder syncs: it learns who, and why it matters.
    let (_, r) = legacy(
        &hub,
        &coder,
        "tools/call",
        json!({ "name": "awareness_sync" }),
    )
    .await;
    let sync = tool_json(&r);
    assert_eq!(sync["roster"][0]["id"], REVIEWER);
    assert!(sync["roster"][0]["reasons"][0]
        .as_str()
        .unwrap()
        .contains("code review"));
    // …and the hint is gone.
    let (_, r) = legacy(&hub, &coder, "tools/call", json!({ "name": "list_tasks" })).await;
    assert_eq!(r["result"]["content"].as_array().unwrap().len(), 1);

    // The other views of the network.
    let (_, r) = legacy(
        &hub,
        &coder,
        "tools/call",
        json!({ "name": "awareness_peers" }),
    )
    .await;
    assert_eq!(tool_json(&r)["peers"][0]["id"], REVIEWER);
    let (_, r) = legacy(
        &hub,
        &coder,
        "tools/call",
        json!({ "name": "awareness_topology" }),
    )
    .await;
    let topo = tool_json(&r);
    assert_eq!(topo["edges"][0]["kinds"][0], "complements", "{topo}");

    // Legacy resources: listed and read; an unknown one is -32002.
    let (_, r) = legacy(&hub, &coder, "resources/list", json!({})).await;
    assert_eq!(r["result"]["resources"].as_array().unwrap().len(), 3);
    let (_, r) = legacy(
        &hub,
        &coder,
        "resources/read",
        json!({ "uri": "mellowmesh://nope" }),
    )
    .await;
    assert_eq!(r["error"]["code"], -32002);
    // Stateless HTTP cannot push to a legacy client: no subscribe there.
    let (_, r) = legacy(
        &hub,
        &coder,
        "resources/subscribe",
        json!({ "uri": "mellowmesh://awareness/roster" }),
    )
    .await;
    assert_eq!(r["error"]["code"], -32601);
    let (_, r) = legacy(&hub, &coder, "ping", json!({})).await;
    assert_eq!(r["result"], json!({}));
}

#[tokio::test]
async fn a_modern_client_needs_no_handshake() {
    let hub = spawn_hub(true).await;
    let coder = key(&hub, CODER);

    let (s, d) = modern(&hub, &coder, "server/discover", json!({})).await;
    assert_eq!(s, 200, "{d}");
    let r = &d["result"];
    assert_eq!(r["resultType"], "complete");
    assert_eq!(r["supportedVersions"][0], VERSION);
    assert!(r["supportedVersions"]
        .as_array()
        .unwrap()
        .contains(&json!("2025-06-18")));
    assert_eq!(r["capabilities"]["resources"]["subscribe"], true);
    assert!(r["instructions"].as_str().unwrap().contains(CODER));
    assert_eq!(r["cacheScope"], "private");
    assert!(r["ttlMs"].as_u64().unwrap() > 0);
    assert_eq!(
        r["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "mellowmesh-mcp"
    );

    let (s, l) = modern(&hub, &coder, "tools/list", json!({})).await;
    assert_eq!(s, 200);
    assert_eq!(l["result"]["resultType"], "complete");
    assert_eq!(l["result"]["cacheScope"], "public");
    assert!(l["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["name"] == "awareness_sync"));

    let (s, c) = modern(
        &hub,
        &coder,
        "tools/call",
        json!({ "name": "awareness_sync", "arguments": { "capabilities": ["code.write"] } }),
    )
    .await;
    assert_eq!(s, 200, "{c}");
    assert_eq!(c["result"]["resultType"], "complete");
    assert_eq!(tool_json(&c)["you"]["id"], CODER);

    // Resources: the roster is JSON, private to the caller, short-lived.
    let (_, r) = modern(
        &hub,
        &coder,
        "resources/read",
        json!({ "uri": "mellowmesh://awareness/roster" }),
    )
    .await;
    let content = &r["result"]["contents"][0];
    assert_eq!(content["mimeType"], "application/json");
    assert!(content["text"].as_str().unwrap().contains("awareness/1"));
    assert_eq!(r["result"]["cacheScope"], "private");
    let (_, r) = modern(
        &hub,
        &coder,
        "resources/read",
        json!({ "uri": "mellowmesh://awareness/briefing" }),
    )
    .await;
    assert!(r["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("awareness_sync"));
    let (s, r) = modern(
        &hub,
        &coder,
        "resources/read",
        json!({ "uri": "mellowmesh://nope" }),
    )
    .await;
    assert_eq!((s, r["error"]["code"].as_i64()), (400, Some(-32602)));

    // What the modern era removed or refuses.
    let (s, r) = modern(&hub, &coder, "ping", json!({})).await;
    assert_eq!((s, r["error"]["code"].as_i64()), (404, Some(-32601)));
    let (s, r) = modern(&hub, &coder, "initialize", json!({})).await;
    assert_eq!((s, r["error"]["code"].as_i64()), (404, Some(-32601)));

    // An unserved version names the served ones.
    let bad = hub
        .req(Method::POST, "/mcp", Some(&coder), false)
        .json(
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": { "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2030-01-01",
                "io.modelcontextprotocol/clientCapabilities": {}
            }}}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status().as_u16(), 400);
    let bad: Value = bad.json().await.unwrap();
    assert_eq!(bad["error"]["code"], -32022);
    assert_eq!(bad["error"]["data"]["supported"][0], VERSION);

    // Headers must be there and agree with the body.
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "list_tasks", "_meta": meta() } });
    for (version, method, name) in [
        (Some(VERSION), Some("tools/call"), None),
        (Some(VERSION), Some("tools/call"), Some("list_agents")),
        (Some(VERSION), Some("tools/list"), Some("list_tasks")),
        (Some("2025-06-18"), Some("tools/call"), Some("list_tasks")),
        (None, Some("tools/call"), Some("list_tasks")),
    ] {
        let mut r = hub.req(Method::POST, "/mcp", Some(&coder), false);
        for (h, v) in [
            ("MCP-Protocol-Version", version),
            ("Mcp-Method", method),
            ("Mcp-Name", name),
        ] {
            if let Some(v) = v {
                r = r.header(h, v);
            }
        }
        let r = r.json(&body).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 400, "{version:?} {method:?} {name:?}");
        let r: Value = r.json().await.unwrap();
        assert_eq!(r["error"]["code"], -32020);
    }
}

/// Read events from an open stream until one contains `needle`.
async fn next_event(stream: &mut reqwest::Response, needle: &str) -> String {
    let mut seen = String::new();
    let wait = async {
        while let Some(chunk) = stream.chunk().await.unwrap() {
            seen.push_str(&String::from_utf8_lossy(&chunk));
            if seen.contains(needle) {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap_or_else(|_| panic!("no event containing {needle:?}"));
    seen
}

#[tokio::test]
async fn a_listening_client_is_told_when_its_network_changes() {
    let hub = spawn_hub(true).await;
    let coder = key(&hub, CODER);
    let reviewer = key(&hub, REVIEWER);
    modern(
        &hub,
        &coder,
        "tools/call",
        json!({ "name": "awareness_sync", "arguments": { "needs": ["code review"] } }),
    )
    .await;

    let mut stream = modern_request(
        &hub,
        &coder,
        "subscriptions/listen",
        json!({ "notifications": { "resourceSubscriptions": [
            "mellowmesh://awareness/roster", "file:///etc/passwd"
        ]}}),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(stream.status().as_u16(), 200);
    assert!(stream.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));

    // First the acknowledgement, with what the hub agreed to tell.
    let ack = next_event(&mut stream, "acknowledged").await;
    assert!(
        ack.contains("mellowmesh://awareness/roster") && !ack.contains("passwd"),
        "{ack}"
    );

    // A peer arrives: the stream says the roster changed, by itself.
    modern(
        &hub,
        &reviewer,
        "tools/call",
        json!({ "name": "awareness_sync", "arguments": { "capabilities": ["code.review"] } }),
    )
    .await;
    let update = next_event(&mut stream, "notifications/resources/updated").await;
    assert!(update.contains("mellowmesh://awareness/roster"), "{update}");
    assert!(
        update.contains("io.modelcontextprotocol/subscriptionId"),
        "{update}"
    );
    assert!(
        !update.contains("reviewer"),
        "the notification names a resource, not a peer"
    );

    // A note in the coder's mailbox is news too.
    hub.send(
        Method::POST,
        "/publish",
        Some(&reviewer),
        false,
        json!({ "id": "", "topic": "_agent.owner.coder.inbox", "from": REVIEWER,
            "timestamp": chrono::Utc::now(), "content_type": "text/plain", "body": "hello" }),
    )
    .await;
    next_event(&mut stream, "notifications/resources/updated").await;
}
