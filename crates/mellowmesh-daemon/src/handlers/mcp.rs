//! Streamable HTTP MCP endpoint (`POST /mcp`).
//!
//! Lets remote MCP clients (Claude Mobile/web connectors, or anything
//! speaking the Streamable HTTP transport) join the fabric — including
//! through the relay at `https://<relay>/hub/<id>/mcp`. Each JSON-RPC
//! message is answered with a single JSON response (stateless mode).
//! Notifications (messages without an `id`) are acknowledged with `202` and
//! no body; batches are not supported.
//!
//! The endpoint is dual-era (`mellowmesh_client::mcp_proto`): a request
//! carrying the 2026-07-28 metadata is served without a handshake, with
//! its `MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` headers checked
//! against the body; anything else is served as before (`initialize`).
//! A modern `subscriptions/listen` is answered with an event stream that
//! tells the client when the awareness resources changed for its agent.
//!
//! Tool calls are dispatched through the shared `mellowmesh_client::mcp`
//! module against the daemon's own loopback API, carrying the caller's
//! bearer token — so scopes and decision integrity apply to remote MCP
//! exactly as they do everywhere else.

use crate::auth::AuthContext;
use crate::state::AppState;
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, Uri},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    Extension, Json,
};
use mellowmesh_client::mcp::Session;
use mellowmesh_client::mcp_proto::{self, Call, Era, Incoming, Outcome};
use serde_json::Value;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::time::{Duration, Instant};

/// A listen stream ends by itself after this long (the client listens
/// again): a key revoked meanwhile stops being served.
const LISTEN_MAX: Duration = Duration::from_secs(15 * 60);
/// A listen stream looks at the network at least this often.
const LISTEN_CHECK: Duration = Duration::from_secs(30);
/// After a change, a listen stream waits this long for the changes that
/// come with it before it says so.
const LISTEN_SETTLE: Duration = Duration::from_millis(400);

fn respond(status: u16, body: Value) -> Response {
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
        Json(body),
    )
        .into_response()
}

/// The caller's bearer token: the Authorization header, else `?token=`. The
/// auth middleware already refused a person's token in the URL, so a query
/// token reaching here is an agent's (web connectors without headers).
fn caller_token(headers: &HeaderMap, uri: &Uri) -> Option<String> {
    // Same precedence as the middleware: a Bearer header wins; any other
    // Authorization scheme is ignored and the URL token is used — the one
    // the middleware already checked is an agent's.
    if let Some(t) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        return Some(t.trim().to_string());
    }
    // The same parse as the auth middleware, so the token checked there is
    // exactly the one used here.
    crate::auth::query_token(uri.query())
}

pub async fn handle_mcp(
    State(state): State<AppState>,
    Extension(ctx): Extension<AuthContext>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let req: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return respond(
                200,
                mcp_proto::error(
                    Value::Null,
                    mcp_proto::PARSE_ERROR,
                    format!("Parse error: {e}"),
                ),
            )
        }
    };
    let call = match mcp_proto::parse(&req) {
        // A message without an id is a notification: never answered.
        Incoming::Notification { .. } => return StatusCode::ACCEPTED.into_response(),
        Incoming::Reject(response) => {
            return respond(mcp_proto::http_status(&response, true), response)
        }
        Incoming::Call(call) => call,
    };
    let modern = call.era == Era::Modern;
    if let Err(why) = mcp_proto::check_http_headers(&call, |name| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }) {
        return respond(
            400,
            mcp_proto::error(call.id, mcp_proto::HEADER_MISMATCH, why),
        );
    }

    // Dispatch against our own loopback API with the caller's token, so the
    // caller's scopes bound what the tools can do. Loopback (not `new`) so
    // a MELLOWMESH_URL in the daemon's env can't bounce this back out
    // through the relay. Clients are reused per caller.
    let token = caller_token(&headers, &uri);
    let client = state.caches.mcp_client(state.port, token.as_deref());
    // The agent this request speaks for is the one its key names.
    let agent = ctx
        .principal
        .as_ref()
        .filter(|p| p.kind == "agent")
        .map(|p| p.id.clone());
    let session = Session::new(agent.clone());

    match mcp_proto::handle(&client, &session, call, false).await {
        Outcome::Reply(response) => respond(mcp_proto::http_status(&response, modern), response),
        Outcome::Subscribe(call) => listen(state, ctx, agent, call),
    }
}

/// What a listen stream carries from one event to the next.
struct Listening {
    state: AppState,
    ctx: AuthContext,
    agent: Option<String>,
    id: Value,
    uris: Vec<String>,
    changes: tokio::sync::watch::Receiver<u64>,
    queue: VecDeque<Value>,
    last: Option<String>,
    started: Option<Instant>,
    done: bool,
}

/// Answer `subscriptions/listen`: acknowledge, then tell the client each
/// time the network changed for its agent, until it closes the stream.
fn listen(state: AppState, ctx: AuthContext, agent: Option<String>, call: Call) -> Response {
    let uris = mcp_proto::live_uris(&mcp_proto::requested_uris(&call));
    let changes = state.caches.awareness.watch();
    let start = Listening {
        state,
        ctx,
        agent,
        id: call.id,
        uris,
        changes,
        queue: VecDeque::new(),
        last: None,
        started: None,
        done: false,
    };
    let stream = futures_util::stream::unfold(start, |mut st| async move {
        loop {
            if let Some(message) = st.queue.pop_front() {
                let event = Event::default().event("message").data(message.to_string());
                return Some((Ok::<Event, Infallible>(event), st));
            }
            if st.done {
                return None;
            }
            let Some(started) = st.started else {
                // First: the acknowledgement, and where the network stands.
                st.started = Some(Instant::now());
                st.last = crate::awareness::signature(&st.state, &st.ctx, st.agent.as_deref());
                st.queue
                    .push_back(mcp_proto::subscription_ack(&st.id, &st.uris));
                continue;
            };
            if started.elapsed() >= LISTEN_MAX {
                st.done = true;
                st.queue.push_back(mcp_proto::subscription_end(&st.id));
                continue;
            }
            if tokio::time::timeout(LISTEN_CHECK, st.changes.changed())
                .await
                .is_ok()
            {
                // One arrival moves the roster several times in a row
                // (registration, profile, presence): say it once.
                tokio::time::sleep(LISTEN_SETTLE).await;
                st.changes.borrow_and_update();
            }
            let now = crate::awareness::signature(&st.state, &st.ctx, st.agent.as_deref());
            if now != st.last {
                st.last = now;
                for uri in &st.uris {
                    st.queue
                        .push_back(mcp_proto::resource_updated(uri, Some(&st.id)));
                }
            }
        }
    });
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response();
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}
