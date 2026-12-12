//! Outbound link to a MellowMesh relay.
//!
//! When `MELLOWMESH_RELAY_URL` is set, the daemon dials the relay's `/link`
//! WebSocket endpoint, registers its hub id, and then serves forwarded HTTP
//! requests by replaying them against its own local API — so every remote
//! request passes through the exact same authentication and scope
//! enforcement as a local one. No inbound port is ever opened.

use crate::state::AppState;
use futures_util::{SinkExt, StreamExt};
use mellowmesh_core::relay::RelayFrame;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message as WsMessage;

pub struct RelayConfig {
    pub relay_url: String,
    pub hub_id: String,
    pub link_key: String,
}

/// Resolve the relay configuration. Hub id and link key are generated on
/// first use and persisted so the hub URL stays stable across restarts.
pub fn load_config(store: &mellowmesh_store::Store) -> Option<RelayConfig> {
    let relay_url = std::env::var("MELLOWMESH_RELAY_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())?;

    let hub_id = match store.get_config("relay_hub_id") {
        Ok(Some(id)) => id,
        _ => {
            let id = ulid::Ulid::new().to_string().to_lowercase();
            let _ = store.set_config("relay_hub_id", &id);
            id
        }
    };
    let link_key = match store.get_config("relay_link_key") {
        Ok(Some(key)) => key,
        _ => {
            let key = mellowmesh_core::auth::generate_token();
            let _ = store.set_config("relay_link_key", &key);
            key
        }
    };
    Some(RelayConfig {
        relay_url: relay_url.trim_end_matches('/').to_string(),
        hub_id,
        link_key,
    })
}

pub fn start(state: AppState, config: RelayConfig, local_port: u16) {
    let ws_url = format!(
        "{}/link",
        config
            .relay_url
            .replacen("https://", "wss://", 1)
            .replacen("http://", "ws://", 1)
    );
    tracing::info!(
        "Relay link enabled. Your hub will be reachable at: {}/hub/{}",
        config.relay_url,
        config.hub_id
    );

    tokio::spawn(async move {
        let mut backoff = Duration::from_secs(1);
        loop {
            match run_link(&state, &ws_url, &config, local_port).await {
                Ok(_) => {
                    tracing::warn!("Relay link closed; reconnecting...");
                    backoff = Duration::from_secs(1);
                }
                Err(e) => {
                    tracing::warn!("Relay link error ({}); retrying in {:?}", e, backoff);
                }
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(60));
        }
    });
}

async fn run_link(
    state: &AppState,
    ws_url: &str,
    config: &RelayConfig,
    local_port: u16,
) -> anyhow::Result<()> {
    let (ws_stream, _) =
        tokio::time::timeout(LINK_IDLE_TIMEOUT, tokio_tungstenite::connect_async(ws_url)).await??;
    let (mut ws_tx, mut ws_rx) = ws_stream.split();

    ws_tx
        .send(WsMessage::Text(serde_json::to_string(
            &RelayFrame::Register {
                hub_id: config.hub_id.clone(),
                link_key: config.link_key.clone(),
            },
        )?))
        .await?;

    // Single writer task fed by the per-request executors. It also pings the
    // relay periodically so a half-open link is noticed.
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<RelayFrame>(256);
    let mut writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval_at(
            tokio::time::Instant::now() + LINK_PING_EVERY,
            LINK_PING_EVERY,
        );
        loop {
            tokio::select! {
                frame = out_rx.recv() => {
                    let Some(frame) = frame else { break };
                    let Ok(text) = serde_json::to_string(&frame) else {
                        continue;
                    };
                    if ws_tx.send(WsMessage::Text(text)).await.is_err() {
                        break;
                    }
                }
                _ = ping.tick() => {
                    if ws_tx.send(WsMessage::Ping(Vec::new())).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    // Every request replayed for a relay client is marked remote, so it is
    // never treated as a trusted local caller.
    let marker = state.access.remote_marker.clone();
    let http = remote_dispatch_client(&marker);
    let base = format!("http://127.0.0.1:{local_port}");
    // Live subscription bridges opened on behalf of remote clients, keyed by
    // stream id, with a generation so a finished bridge only removes itself.
    let streams: Arc<Mutex<HashMap<String, (u64, tokio::task::AbortHandle)>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut next_generation: u64 = 0;

    let reader_result: anyhow::Result<()> = async {
        loop {
            // Nothing at all (not even a pong) for LINK_IDLE_TIMEOUT means
            // the link is dead: reconnect.
            let msg = match tokio::time::timeout(LINK_IDLE_TIMEOUT, ws_rx.next()).await {
                Ok(Some(msg)) => msg,
                Ok(None) => break,
                Err(_) => anyhow::bail!("relay link idle for {:?}", LINK_IDLE_TIMEOUT),
            };
            match msg? {
                WsMessage::Text(text) => {
                    let Ok(frame) = serde_json::from_str::<RelayFrame>(&text) else {
                        continue;
                    };
                    match frame {
                        RelayFrame::Registered { hub_id } => {
                            tracing::info!("Relay accepted hub '{}'", hub_id);
                        }
                        RelayFrame::Error { message } => {
                            anyhow::bail!("Relay rejected link: {message}");
                        }
                        RelayFrame::Request {
                            id,
                            method,
                            path,
                            query,
                            authorization,
                            body,
                            headers,
                            stream_id,
                        } => {
                            let out = out_tx.clone();
                            // Only an absolute path on this hub may be
                            // forwarded; anything else could redirect the
                            // loopback request to another host.
                            if !is_forwardable_path(&path) {
                                let _ = out
                                    .send(RelayFrame::Response {
                                        id,
                                        status: 400,
                                        content_type: Some("text/plain".to_string()),
                                        body: Some("Invalid request path".to_string()),
                                        streaming: false,
                                    })
                                    .await;
                                continue;
                            }
                            let http = http.clone();
                            let base = base.clone();
                            let streams_map = streams.clone();
                            let sid = stream_id.clone();
                            next_generation += 1;
                            let generation = next_generation;
                            // As for a subscription bridge: hold the lock
                            // across spawn + insert.
                            let mut map = streams.lock().unwrap();
                            let handle = tokio::spawn(async move {
                                let request = LocalRequest {
                                    method,
                                    path,
                                    query,
                                    authorization,
                                    body,
                                    headers,
                                };
                                answer_request(&http, &base, id, request, sid.as_deref(), &out)
                                    .await;
                                if let Some(sid) = sid {
                                    let mut map = streams_map.lock().unwrap();
                                    if map.get(&sid).is_some_and(|(g, _)| *g == generation) {
                                        map.remove(&sid);
                                    }
                                }
                            });
                            // An event-stream answer is stopped like a
                            // subscription: by a `StreamClose` for its id.
                            if let Some(sid) = stream_id {
                                if let Some((_, old)) =
                                    map.insert(sid, (generation, handle.abort_handle()))
                                {
                                    old.abort();
                                }
                            }
                        }
                        RelayFrame::StreamOpen { stream_id, query } => {
                            let out = out_tx.clone();
                            let streams_map = streams.clone();
                            let sid = stream_id.clone();
                            let marker = marker.clone();
                            next_generation += 1;
                            let generation = next_generation;
                            // Hold the lock across spawn + insert so the
                            // bridge's own cleanup cannot run before it is
                            // registered.
                            let mut map = streams.lock().unwrap();
                            let handle = tokio::spawn(async move {
                                run_stream_bridge(
                                    local_port,
                                    &marker,
                                    sid.clone(),
                                    query,
                                    out.clone(),
                                )
                                .await;
                                {
                                    let mut map = streams_map.lock().unwrap();
                                    if map.get(&sid).is_some_and(|(g, _)| *g == generation) {
                                        map.remove(&sid);
                                    }
                                }
                                let _ = out.send(RelayFrame::StreamClose { stream_id: sid }).await;
                            });
                            // A reused stream id replaces (and stops) the
                            // previous bridge instead of leaking it.
                            if let Some((_, old)) =
                                map.insert(stream_id, (generation, handle.abort_handle()))
                            {
                                old.abort();
                            }
                        }
                        RelayFrame::StreamClose { stream_id } => {
                            if let Some((_, handle)) = streams.lock().unwrap().remove(&stream_id) {
                                handle.abort();
                            }
                        }
                        _ => {}
                    }
                }
                WsMessage::Close(_) => break,
                _ => {}
            }
        }
        Ok(())
    }
    .await;

    writer.abort();
    let _ = (&mut writer).await;
    // The relay link is gone: tear down every local subscription bridge.
    for (_, (_, handle)) in streams.lock().unwrap().drain() {
        handle.abort();
    }
    reader_result
}

/// The loopback client used to replay relayed requests: like
/// [`crate::state::loopback_http_client`], plus the remote marker header.
fn remote_dispatch_client(marker: &str) -> reqwest::Client {
    let mut headers = reqwest::header::HeaderMap::new();
    if let Ok(v) = reqwest::header::HeaderValue::from_str(marker) {
        headers.insert(crate::access::REMOTE_MARKER_HEADER, v);
    }
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .default_headers(headers)
        .build()
        .unwrap_or_default()
}

/// Ping the relay this often.
const LINK_PING_EVERY: Duration = Duration::from_secs(30);
/// Treat the link as dead after this long without any inbound frame.
const LINK_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

/// A forwarded request path must be an absolute path on this hub: it starts
/// with a single `/` (not `//`, which would be read as an authority) and
/// contains no backslash or control characters.
pub fn is_forwardable_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains('\\')
        && !path.chars().any(|c| c.is_control() || c == ' ')
}

/// Bridge one remote subscription: open a local WebSocket (the query carries
/// the pattern and the remote client's token, so daemon auth applies) and
/// forward every delivered message up the relay link.
async fn run_stream_bridge(
    local_port: u16,
    marker: &str,
    stream_id: String,
    query: Option<String>,
    out: tokio::sync::mpsc::Sender<RelayFrame>,
) {
    let url = format!(
        "ws://127.0.0.1:{local_port}/ws{}",
        query.map(|q| format!("?{q}")).unwrap_or_default()
    );
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let (mut request, marker) = match (url.into_client_request(), marker.parse()) {
        (Ok(r), Ok(m)) => (r, m),
        _ => {
            tracing::debug!("Stream bridge {} has an invalid query", stream_id);
            return;
        }
    };
    request
        .headers_mut()
        .insert(crate::access::REMOTE_MARKER_HEADER, marker);
    let ws = match tokio_tungstenite::connect_async(request).await {
        Ok((ws, _)) => ws,
        Err(e) => {
            tracing::debug!("Stream bridge {} failed to open: {}", stream_id, e);
            return;
        }
    };
    let (_ws_tx, mut ws_rx) = ws.split();
    while let Some(Ok(msg)) = ws_rx.next().await {
        match msg {
            WsMessage::Text(text) => {
                if out
                    .send(RelayFrame::StreamData {
                        stream_id: stream_id.clone(),
                        text,
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
            WsMessage::Close(_) => break,
            _ => {}
        }
    }
}

/// A request a relay forwarded for a remote client.
struct LocalRequest {
    method: String,
    path: String,
    query: Option<String>,
    authorization: Option<String>,
    body: Option<String>,
    /// The client's forwarded headers; `None` from a relay that predates them.
    headers: Option<std::collections::BTreeMap<String, String>>,
}

/// The request headers to replay locally besides `Authorization`: only the
/// allow-listed ones, whatever the relay sent. A relay that predates them
/// cannot carry the headers MCP 2026-07-28 requires, so for `/mcp` they are
/// read from the body the client wrote.
fn replayed_headers(request: &LocalRequest) -> Vec<(String, String)> {
    match &request.headers {
        Some(sent) => mellowmesh_core::relay::FORWARDED_HEADERS
            .iter()
            .filter_map(|name| Some((name.to_string(), sent.get(*name)?.clone())))
            .collect(),
        None if request.path == "/mcp" => request
            .body
            .as_deref()
            .map(mellowmesh_client::mcp_proto::http_headers_for)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
        None => Vec::new(),
    }
}

async fn execute_local(
    http: &reqwest::Client,
    base: &str,
    request: LocalRequest,
) -> anyhow::Result<reqwest::Response> {
    anyhow::ensure!(is_forwardable_path(&request.path), "invalid request path");
    let mut url = format!("{base}{}", request.path);
    if let Some(q) = &request.query {
        url = format!("{url}?{q}");
    }
    let method = reqwest::Method::from_bytes(request.method.as_bytes())?;
    let mut req = http.request(method, &url);
    for (name, value) in replayed_headers(&request) {
        req = req.header(name, value);
    }
    if let Some(auth) = &request.authorization {
        req = req.header(reqwest::header::AUTHORIZATION, auth);
    }
    if let Some(b) = request.body {
        req = req
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(b);
    }
    Ok(req.send().await?)
}

/// Run a forwarded request against the local API and send the answer up
/// the link. An event-stream answer is passed on as it comes, on
/// `stream_id`, until it ends or this task is stopped (`StreamClose`).
async fn answer_request(
    http: &reqwest::Client,
    base: &str,
    id: String,
    request: LocalRequest,
    stream_id: Option<&str>,
    out: &tokio::sync::mpsc::Sender<RelayFrame>,
) {
    let plain = |id: String, status: u16, text: String| RelayFrame::Response {
        id,
        status,
        content_type: Some("text/plain".to_string()),
        body: Some(text),
        streaming: false,
    };
    let resp = match execute_local(http, base, request).await {
        Ok(resp) => resp,
        Err(e) => {
            let _ = out
                .send(plain(id, 502, format!("Local forward failed: {e}")))
                .await;
            return;
        }
    };
    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let is_stream = content_type
        .as_deref()
        .is_some_and(|ct| ct.to_ascii_lowercase().starts_with("text/event-stream"));
    if !is_stream {
        let body = resp.text().await.ok();
        let _ = out
            .send(RelayFrame::Response {
                id,
                status,
                content_type,
                body,
                streaming: false,
            })
            .await;
        return;
    }
    let Some(stream_id) = stream_id else {
        // Never buffer a stream that does not end: say why instead.
        let _ = out
            .send(plain(
                id,
                501,
                "This relay cannot carry an event stream. Update the relay, or ask again without one."
                    .to_string(),
            ))
            .await;
        return;
    };
    if out
        .send(RelayFrame::Response {
            id,
            status,
            content_type,
            body: None,
            streaming: true,
        })
        .await
        .is_err()
    {
        return;
    }
    pump_event_stream(resp, stream_id, out).await;
    let _ = out
        .send(RelayFrame::StreamClose {
            stream_id: stream_id.to_string(),
        })
        .await;
}

/// Pass a response body on as text frames, never cutting a character in two.
async fn pump_event_stream(
    mut resp: reqwest::Response,
    stream_id: &str,
    out: &tokio::sync::mpsc::Sender<RelayFrame>,
) {
    let mut pending: Vec<u8> = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        pending.extend_from_slice(&chunk);
        let valid = match std::str::from_utf8(&pending) {
            Ok(_) => pending.len(),
            // Not text at all: stop.
            Err(e) if e.error_len().is_some() => break,
            // A character continues in the next chunk.
            Err(e) => e.valid_up_to(),
        };
        if valid == 0 {
            continue;
        }
        let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
        pending.drain(..valid);
        if out
            .send(RelayFrame::StreamData {
                stream_id: stream_id.to_string(),
                text,
            })
            .await
            .is_err()
        {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_paths_must_stay_on_this_hub() {
        assert!(is_forwardable_path("/tasks"));
        assert!(is_forwardable_path("/wiki/w/pages/a/b.md"));
        assert!(!is_forwardable_path("@169.254.169.254/latest"));
        assert!(!is_forwardable_path("//169.254.169.254/latest"));
        assert!(!is_forwardable_path(""));
        assert!(!is_forwardable_path("tasks"));
        assert!(!is_forwardable_path("/\\evil"));
        assert!(!is_forwardable_path("/a b"));
        assert!(!is_forwardable_path("/a\r\nHost: x"));
    }
}
