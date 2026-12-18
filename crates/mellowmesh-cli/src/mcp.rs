//! Stdio MCP server for `mellowmesh mcp`.
//!
//! The protocol itself (both eras, tools, resources) lives in
//! `mellowmesh_client::mcp_proto`, shared with the hub's HTTP endpoint.
//! What is specific to stdio is here: the process stays alive next to the
//! agent that loaded it, so it can
//!
//! * know who that agent is (`MELLOWMESH_AGENT`, the key's principal, or
//!   the id the agent gives to `awareness_sync`);
//! * keep it present on the network with a heartbeat while it is loaded;
//! * push `notifications/resources/updated` to a client that subscribed to
//!   the awareness resources, the moment the network around the agent
//!   changes (`subscriptions/listen`, or the legacy `resources/subscribe`).

use mellowmesh_client::mcp::Session;
use mellowmesh_client::mcp_proto::{
    self, awareness_signature, Call, Era, Incoming, Outcome, LIVE_RESOURCES,
};
use mellowmesh_client::MellowMeshClient;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncBufReadExt;

type Out = Arc<tokio::sync::Mutex<tokio::io::Stdout>>;

/// Seconds between two looks at the network (and two heartbeats).
fn poll_interval() -> Duration {
    let secs = std::env::var("MELLOWMESH_AWARENESS_POLL_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(30)
        .clamp(2, 600);
    Duration::from_secs(secs)
}

/// What the client asked to be told about.
#[derive(Default)]
struct Subscriptions {
    /// Legacy `resources/subscribe` URIs.
    legacy: BTreeSet<String>,
    /// Modern `subscriptions/listen` streams: request id and its URIs.
    listens: Vec<(Value, Vec<String>)>,
}

impl Subscriptions {
    /// Apply a subscription call. Returns the messages to write, in order.
    fn apply(&mut self, call: &Call) -> Vec<Value> {
        match (call.era, call.method.as_str()) {
            (Era::Modern, _) => {
                let uris = mcp_proto::live_uris(&mcp_proto::requested_uris(call));
                self.listens.retain(|(id, _)| *id != call.id);
                self.listens.push((call.id.clone(), uris.clone()));
                // The acknowledgement comes first; the request stays open
                // until the client cancels it.
                vec![mcp_proto::subscription_ack(&call.id, &uris)]
            }
            (Era::Legacy, method) => {
                let uri = call.params.get("uri").and_then(Value::as_str);
                match uri {
                    Some(u) if LIVE_RESOURCES.contains(&u) => {
                        if method == "resources/subscribe" {
                            self.legacy.insert(u.to_string());
                        } else {
                            self.legacy.remove(u);
                        }
                        vec![mcp_proto::result(call, serde_json::json!({}))]
                    }
                    _ => vec![mcp_proto::error(
                        call.id.clone(),
                        mcp_proto::INVALID_PARAMS,
                        "Invalid params: this resource cannot be subscribed to",
                    )],
                }
            }
        }
    }

    /// The client cancelled a request: a listen stream ends.
    fn cancel(&mut self, request_id: &Value) {
        self.listens.retain(|(id, _)| id != request_id);
    }

    /// The notifications to send when the network changed.
    fn updates(&self) -> Vec<Value> {
        let mut out: Vec<Value> = self
            .legacy
            .iter()
            .map(|u| mcp_proto::resource_updated(u, None))
            .collect();
        for (id, uris) in &self.listens {
            out.extend(
                uris.iter()
                    .map(|u| mcp_proto::resource_updated(u, Some(id))),
            );
        }
        out
    }
}

/// Who this server speaks for, when it can be known at start.
async fn startup_agent(client: &MellowMeshClient) -> Option<String> {
    if let Ok(a) = std::env::var("MELLOWMESH_AGENT") {
        let a = a.trim().to_string();
        if a.starts_with("agent://") {
            return Some(a);
        }
    }
    match client.whoami().await {
        Ok(me) if me.kind.as_deref() == Some("agent") => me.principal,
        _ => None,
    }
}

/// Keep the agent present and tell the client when its network changed.
fn start_watcher(
    client: MellowMeshClient,
    session: Arc<Session>,
    subs: Arc<Mutex<Subscriptions>>,
    out: Out,
) {
    session.set_background();
    tokio::spawn(async move {
        let every = poll_interval();
        let mut last: Option<String> = None;
        loop {
            // The heartbeat, the hint for the next tool result, and the
            // signature to compare, in one call.
            let now = awareness_signature(&client, &session).await;
            if let (Some(before), Some(after)) = (&last, &now) {
                if before != after {
                    let updates = subs.lock().unwrap_or_else(|p| p.into_inner()).updates();
                    for u in updates {
                        let _ = write_message(&out, &u).await;
                    }
                }
            }
            if now.is_some() {
                last = now;
            }
            tokio::time::sleep(every).await;
        }
    });
}

pub async fn run_mcp_server(port: u16) -> anyhow::Result<()> {
    let client = MellowMeshClient::connect_with_port(port).await?;
    let session = Arc::new(Session::new(startup_agent(&client).await));
    let subs = Arc::new(Mutex::new(Subscriptions::default()));
    let out: Out = Arc::new(tokio::sync::Mutex::new(tokio::io::stdout()));
    start_watcher(client.clone(), session.clone(), subs.clone(), out.clone());

    let mut reader = tokio::io::BufReader::new(tokio::io::stdin());
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).await? == 0 {
            break; // EOF: the client is gone
        }
        if line.trim().is_empty() {
            continue;
        }
        match mcp_proto::parse_line(&line) {
            Incoming::Reject(response) => {
                let _ = write_message(&out, &response).await;
            }
            Incoming::Notification { method, params } => {
                if method == "notifications/cancelled" {
                    if let Some(id) = params.get("requestId") {
                        subs.lock().unwrap_or_else(|p| p.into_inner()).cancel(id);
                    }
                }
            }
            Incoming::Call(call) => match mcp_proto::handle(&client, &session, call, true).await {
                Outcome::Reply(response) => {
                    let _ = write_message(&out, &response).await;
                }
                Outcome::Subscribe(call) => {
                    let messages = subs.lock().unwrap_or_else(|p| p.into_inner()).apply(&call);
                    for m in messages {
                        let _ = write_message(&out, &m).await;
                    }
                }
            },
        }
    }
    Ok(())
}

async fn write_message(out: &Out, val: &Value) -> anyhow::Result<()> {
    use tokio::io::AsyncWriteExt;
    // One message per line: serde_json never emits a raw newline.
    let mut s = serde_json::to_string(val)?;
    s.push('\n');
    let mut stdout = out.lock().await;
    stdout.write_all(s.as_bytes()).await?;
    stdout.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mellowmesh_client::mcp::list_tools_schema;
    use mellowmesh_client::mcp_proto::{RES_BRIEFING, RES_ROSTER, RES_TOPOLOGY};
    use serde_json::json;

    fn call(line: &str) -> Call {
        match mcp_proto::parse_line(line) {
            Incoming::Call(c) => c,
            other => panic!("expected a call, got {other:?}"),
        }
    }

    #[test]
    fn tools_list_has_no_respond_decision() {
        let tools = list_tools_schema();
        assert_eq!(tools.len(), 39);
        assert!(tools.iter().all(|t| t["name"] != "respond_decision"));
        for name in ["awareness_sync", "awareness_peers", "awareness_topology"] {
            assert!(tools.iter().any(|t| t["name"] == name), "{name}");
        }
    }

    #[test]
    fn a_modern_listen_is_acknowledged_then_fed_until_cancelled() {
        let mut subs = Subscriptions::default();
        let listen = call(&format!(
            r#"{{"jsonrpc":"2.0","id":"s1","method":"subscriptions/listen","params":{{"notifications":{{"resourceSubscriptions":["{RES_ROSTER}","{RES_BRIEFING}"]}},"_meta":{{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{{}}}}}}}}"#
        ));
        let first = subs.apply(&listen);
        assert_eq!(first.len(), 1);
        assert_eq!(
            first[0]["method"],
            "notifications/subscriptions/acknowledged"
        );
        // The briefing does not change: only the roster was accepted.
        assert_eq!(
            first[0]["params"]["notifications"]["resourceSubscriptions"],
            json!([RES_ROSTER])
        );
        let updates = subs.updates();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0]["method"], "notifications/resources/updated");
        assert_eq!(updates[0]["params"]["uri"], RES_ROSTER);
        assert_eq!(
            updates[0]["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
            "s1"
        );
        subs.cancel(&json!("other"));
        assert_eq!(subs.updates().len(), 1);
        subs.cancel(&json!("s1"));
        assert!(subs.updates().is_empty());
    }

    #[test]
    fn a_legacy_client_subscribes_to_one_resource_at_a_time() {
        let mut subs = Subscriptions::default();
        let sub = |method: &str, uri: &str| {
            call(&format!(
                r#"{{"jsonrpc":"2.0","id":2,"method":"{method}","params":{{"uri":"{uri}"}}}}"#
            ))
        };
        let ok = subs.apply(&sub("resources/subscribe", RES_TOPOLOGY));
        assert_eq!(ok[0]["result"], json!({}));
        let refused = subs.apply(&sub("resources/subscribe", "file:///etc/passwd"));
        assert_eq!(refused[0]["error"]["code"], mcp_proto::INVALID_PARAMS);
        let updates = subs.updates();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0]["params"], json!({ "uri": RES_TOPOLOGY }));
        subs.apply(&sub("resources/unsubscribe", RES_TOPOLOGY));
        assert!(subs.updates().is_empty());
    }
}
