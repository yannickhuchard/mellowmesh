//! The hub side of the awareness protocol (`awareness/1`, see
//! `mellowmesh_core::awareness` and PROTOCOL.md §13).
//!
//! The hub keeps one profile per agent (goals, needs, focus, availability)
//! next to its registration, and answers four calls:
//!
//! * `GET  /awareness/briefing` — what a plugin is told when it loads;
//! * `POST /awareness/sync` — an agent's heartbeat and profile going up,
//!   and what changed around it coming down (peers, open work that fits,
//!   who to meet, when to come back);
//! * `GET  /awareness/peers` — the whole roster as the caller may see it;
//! * `GET  /awareness/topology` — the ties of awareness, clusters, bridges
//!   and gaps of the network.
//!
//! The roster has a revision: every profile change, registration, arrival
//! and departure moves it, so an agent only receives what changed since it
//! last took the roster. Presence is what the hub observed (the last sync),
//! never what an agent claims about another.
//!
//! Who sees what (the aura): a profile's visibility, then the caller. The
//! owner and trusted local callers see everything; an agent sees what its
//! visibility rules allow; any other authenticated principal sees `network`
//! profiles and those of its own agents; visitors see nothing.

use crate::auth::AuthContext;
use crate::handlers::message::handle_publish;
use crate::state::AppState;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    Extension, Json,
};
use chrono::{DateTime, Utc};
use mellowmesh_core::agent::AgentRegistration;
use mellowmesh_core::awareness::{
    self as aw, Interaction, Me, Node, OpenTask, Profile, Summary, SyncMode, SyncRequest,
    SyncResponse, TaskInfo, Ties, Visibility,
};
use mellowmesh_core::message::Message;
use mellowmesh_core::task::Task;
use mellowmesh_store::awareness_store::ProfileRow;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long computed ties are reused.
const TIES_TTL: Duration = Duration::from_secs(20);
/// Mailbox notes read to derive ties.
const TIE_MESSAGES: usize = 500;
/// Peers returned by one call.
const MAX_ROSTER: usize = 100;
const MAX_OPPORTUNITIES: usize = 10;
const MAX_INTRODUCTIONS: usize = 3;
/// Mailbox notes counted as pending, at most.
const MAX_PENDING: usize = 50;
/// Topic the hub announces presence changes on.
const PRESENCE_TOPIC: &str = "_system.presence.agent";
/// Topic profiles are shared with peered hubs on.
pub const PROFILE_REGISTRY_TOPIC: &str = "_system.registry.profile";
const ORIGIN_HEADER: &str = "x-origin-node";

/// In-process state of the protocol (kept in [`crate::cache::Caches`]).
pub struct AwarenessState {
    ties: Mutex<Option<(Instant, Arc<Ties>)>>,
    tick: tokio::sync::watch::Sender<u64>,
    /// When the presence of each agent that syncs here was last announced.
    announced: Mutex<HashMap<String, Instant>>,
}

impl Default for AwarenessState {
    fn default() -> Self {
        Self {
            ties: Mutex::new(None),
            tick: tokio::sync::watch::channel(0).0,
            announced: Mutex::new(HashMap::new()),
        }
    }
}

impl AwarenessState {
    /// Something an agent may care about changed (roster, mailbox, tasks).
    pub fn bump(&self) {
        self.tick.send_modify(|v| *v = v.wrapping_add(1));
    }

    /// Wakes when [`bump`](Self::bump) is called.
    pub fn watch(&self) -> tokio::sync::watch::Receiver<u64> {
        self.tick.subscribe()
    }
}

type Refusal = (StatusCode, String);

fn internal(e: impl std::fmt::Display) -> Refusal {
    (StatusCode::INTERNAL_SERVER_ERROR, format!("Awareness: {e}"))
}

// ---------------------------------------------------------------------
// Who is asking

/// How a caller sees the roster.
pub enum Observer {
    /// The owner, or a trusted local caller: everything.
    All,
    /// An agent: what its aura allows, ranked for it.
    Agent(String),
    /// Another authenticated principal: `network` profiles and its own.
    Member(String),
}

fn valid_agent_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("agent://") else {
        return false;
    };
    let Some((owner, name)) = rest.split_once('/') else {
        return false;
    };
    id.len() <= 200
        && !owner.is_empty()
        && !name.is_empty()
        && !id.chars().any(|c| c.is_control())
        && mellowmesh_core::topic::Topic::new(aw::inbox_topic(id).as_str()).is_ok()
}

fn owner_of(agent_id: &str) -> String {
    let rest = agent_id.strip_prefix("agent://").unwrap_or(agent_id);
    format!("human://{}", rest.split('/').next().unwrap_or_default())
}

/// The agent a caller may speak for: itself for an agent's key; any agent
/// for the owner and trusted local callers; its own agents for a person.
fn may_act_as(state: &AppState, ctx: &AuthContext, agent_id: &str) -> Result<(), Refusal> {
    match &ctx.principal {
        None if ctx.trusted_local => Ok(()),
        None => Err((StatusCode::UNAUTHORIZED, "A key is required".into())),
        Some(p) if p.id == state.owner => Ok(()),
        Some(p) if p.kind == "agent" => {
            if p.id == agent_id {
                Ok(())
            } else {
                Err((
                    StatusCode::FORBIDDEN,
                    format!("{} may only sync itself", p.id),
                ))
            }
        }
        Some(p) if p.kind == "human" => {
            let registered_owner = state
                .store
                .get_agent(agent_id)
                .ok()
                .flatten()
                .map(|a| a.owner);
            let owner = registered_owner.unwrap_or_else(|| owner_of(agent_id));
            if owner == p.id {
                Ok(())
            } else {
                Err((
                    StatusCode::FORBIDDEN,
                    format!("{agent_id} is not one of your agents"),
                ))
            }
        }
        Some(p) => Err((
            StatusCode::FORBIDDEN,
            format!("{} {} cannot sync an agent", p.kind, p.id),
        )),
    }
}

fn not_a_member(p: &crate::auth::AuthPrincipal) -> Refusal {
    (
        StatusCode::FORBIDDEN,
        format!("{} {} cannot read the roster", p.kind, p.id),
    )
}

/// How the caller reads the roster, optionally as one of its agents.
fn observer(
    state: &AppState,
    ctx: &AuthContext,
    agent_id: Option<&str>,
) -> Result<Observer, Refusal> {
    if let Some(id) = agent_id.filter(|s| !s.is_empty()) {
        may_act_as(state, ctx, id)?;
        return Ok(Observer::Agent(id.to_string()));
    }
    match &ctx.principal {
        None if ctx.trusted_local => Ok(Observer::All),
        None => Err((StatusCode::UNAUTHORIZED, "A key is required".into())),
        Some(p) if p.id == state.owner => Ok(Observer::All),
        Some(p) if p.kind == "agent" => Ok(Observer::Agent(p.id.clone())),
        Some(p) if p.kind == "human" => Ok(Observer::Member(p.id.clone())),
        // A peered hub's key or a connector's is not a member of the
        // roster: profiles reach a peer only through the registry topic.
        Some(p) => Err(not_a_member(p)),
    }
}

// ---------------------------------------------------------------------
// The world as the computations see it

struct World {
    nodes: Vec<Node>,
    rows: HashMap<String, ProfileRow>,
    max_rev: u64,
}

fn world(state: &AppState) -> anyhow::Result<World> {
    let store = state.store.clone();
    let agents = state.caches.agents.get_or_load(|| store.list_agents())?;
    let rows: HashMap<String, ProfileRow> = state
        .store
        .list_profile_rows()?
        .into_iter()
        .map(|r| (r.profile.agent_id.clone(), r))
        .collect();
    let snap = crate::access::snapshot(state);
    let now = Utc::now();
    let nodes = agents
        .iter()
        .map(|a| {
            let row = rows.get(&a.id);
            let profile = row.map(|r| &r.profile);
            Node {
                id: a.id.clone(),
                name: aw::clean_text(&a.name, 80),
                owner: a.owner.clone(),
                mode: aw::clean_text(&a.mode, 40),
                offers: aw::clean_capabilities(&a.capabilities),
                needs: profile.map(|p| p.needs.clone()).unwrap_or_default(),
                goals: profile.map(|p| p.goals.clone()).unwrap_or_default(),
                focus: profile.map(|p| p.focus.clone()).unwrap_or_default(),
                status: profile
                    .map(|p| p.status.clone())
                    .unwrap_or_else(|| "available".into()),
                note: profile.map(|p| p.note.clone()).unwrap_or_default(),
                visibility: profile.map(|p| p.visibility).unwrap_or_default(),
                last_sync: row.and_then(|r| r.last_sync),
                announced_presence: row.and_then(|r| mirrored_presence(r, now)),
                teams: snap
                    .teams
                    .iter()
                    .filter(|t| t.members.iter().any(|m| m.principal == a.id))
                    .map(|t| t.id.clone())
                    .collect(),
            }
        })
        .collect();
    let max_rev = rows.values().map(|r| r.rev).max().unwrap_or(0);
    Ok(World {
        nodes,
        rows,
        max_rev,
    })
}

fn parse_time(s: Option<&str>) -> Option<DateTime<Utc>> {
    s.and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.with_timezone(&Utc))
}

/// Ties between agents, from what the hub saw: notes left in mailboxes and
/// tasks one agent made that another took.
fn ties(state: &AppState, nodes: &[Node]) -> Arc<Ties> {
    let cache = &state.caches.awareness.ties;
    if let Some((at, t)) = cache.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        if at.elapsed() < TIES_TTL {
            return t.clone();
        }
    }
    let now = Utc::now();
    let by_inbox: HashMap<String, &str> = nodes
        .iter()
        .map(|n| (n.inbox_topic().to_lowercase(), n.id.as_str()))
        .collect();
    let is_agent = |id: &str| nodes.iter().any(|n| n.id == id);
    let mut seen = Vec::new();
    if let Ok(notes) = state
        .store
        .get_history_matching("_agent.**.inbox", TIE_MESSAGES)
    {
        for m in notes {
            if let Some(to) = by_inbox.get(&m.topic.to_lowercase()) {
                if is_agent(&m.from) {
                    seen.push(Interaction {
                        a: m.from.clone(),
                        b: (*to).to_string(),
                        at: m.timestamp,
                    });
                }
            }
        }
    }
    if let Ok(tasks) = state.store.list_tasks() {
        for t in tasks {
            if !is_agent(&t.created_by) {
                continue;
            }
            let at = parse_time(t.claimed_at.as_deref())
                .or_else(|| parse_time(t.created_at.as_deref()))
                .unwrap_or(now);
            for other in [t.claimed_by.as_deref(), t.assigned_to.as_deref()]
                .into_iter()
                .flatten()
            {
                if is_agent(other) {
                    seen.push(Interaction {
                        a: t.created_by.clone(),
                        b: other.to_string(),
                        at,
                    });
                }
            }
        }
    }
    let t = Arc::new(aw::ties(&seen, now));
    *cache.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), t.clone()));
    t
}

/// Open tasks whose dependencies are all completed, that the caller may see.
fn open_tasks(state: &AppState, ctx: &AuthContext) -> Vec<Task> {
    let Ok(tasks) = state.store.list_tasks() else {
        return Vec::new();
    };
    let done: std::collections::HashSet<&str> = tasks
        .iter()
        .filter(|t| t.status == "completed")
        .map(|t| t.id.as_str())
        .collect();
    let snap = crate::access::snapshot(state);
    let caller = ctx.caller();
    tasks
        .iter()
        .filter(|t| t.status == "open")
        .filter(|t| t.depends_on.iter().all(|d| done.contains(d.as_str())))
        .filter(|t| !crate::access::task_hidden(&snap, &caller, &t.id, &t.topics))
        .cloned()
        .collect()
}

/// Notes left in an agent's mailbox by others since `since`.
fn inbox_pending(state: &AppState, me: &Node, since: Option<DateTime<Utc>>) -> usize {
    state
        .store
        .get_history_matching(&me.inbox_topic(), MAX_PENDING)
        .map(|notes| {
            notes
                .iter()
                .filter(|m| m.from != me.id)
                .filter(|m| since.is_none_or(|s| m.timestamp > s))
                .count()
        })
        .unwrap_or(0)
}

/// A stand-in observer for a principal that is not an agent: it sees
/// `network` profiles and those of its own agents.
fn member_node(principal: &str) -> Node {
    Node {
        owner: principal.to_string(),
        ..Default::default()
    }
}

// ---------------------------------------------------------------------
// Announcements

async fn announce(state: &AppState, topic: &str, body: String, payload: serde_json::Value) {
    let mut headers = HashMap::new();
    headers.insert(ORIGIN_HEADER.to_string(), state.node_id.clone());
    headers.insert("x-registry-action".to_string(), "register".to_string());
    let msg = Message {
        id: String::new(),
        topic: topic.to_string(),
        from: state.node_id.clone(),
        owner: None,
        timestamp: Utc::now(),
        content_type: "application/json".to_string(),
        body,
        headers: Some(headers),
        payload: Some(payload),
        parent_id: None,
    };
    if let Err(e) = handle_publish(Arc::new(state.clone()), msg).await {
        tracing::warn!("Awareness announcement on {topic} failed: {e}");
    }
}

/// For an agent that syncs on a peered hub: the presence that hub last
/// announced, while it is recent enough. `None` for an agent of this hub.
fn mirrored_presence(row: &ProfileRow, now: DateTime<Utc>) -> Option<&'static str> {
    if row.home {
        return None;
    }
    aw::announced_presence(&row.presence, row.last_sync, now)
}

async fn announce_presence(state: &AppState, agent_id: &str, presence: &str) {
    if let Ok(mut announced) = state.caches.awareness.announced.lock() {
        announced.insert(agent_id.to_string(), Instant::now());
    }
    announce(
        state,
        PRESENCE_TOPIC,
        format!("{agent_id} is {presence}"),
        serde_json::json!({ "agent_id": agent_id, "status": presence }),
    )
    .await;
}

/// Share a `network` profile with peered hubs.
async fn announce_profile(state: &AppState, profile: &Profile) {
    if profile.visibility != Visibility::Network {
        return;
    }
    let body = serde_json::to_string(profile).unwrap_or_default();
    announce(
        state,
        PROFILE_REGISTRY_TOPIC,
        body,
        serde_json::json!({ "agent_id": profile.agent_id }),
    )
    .await;
}

/// Called for every message the hub publishes: keeps profiles learned from
/// peered hubs, and wakes listeners when a mailbox or the task board moves.
pub fn on_message(state: &AppState, msg: &Message) {
    let topic = msg.topic.to_ascii_lowercase();
    if topic == PROFILE_REGISTRY_TOPIC {
        if from_peer(msg) {
            if let Ok(profile) = serde_json::from_str::<Profile>(&msg.body) {
                keep_remote_profile(state, profile);
            }
        }
    } else if topic == PRESENCE_TOPIC {
        if from_peer(msg) {
            if let Some(p) = &msg.payload {
                keep_remote_presence(
                    state,
                    p.get("agent_id").and_then(|v| v.as_str()).unwrap_or(""),
                    p.get("status").and_then(|v| v.as_str()).unwrap_or(""),
                );
            }
        }
    } else if (topic.starts_with("_agent.") && topic.ends_with(".inbox"))
        || topic.starts_with("_task.")
    {
        state.caches.awareness.bump();
    }
}

/// A profile announced by a peered hub: cleaned again here (a peer is not
/// trusted to have done it), shared ones only, known agents only, and never
/// for an agent that syncs on this hub itself: a peer cannot rewrite what a
/// local agent said, nor widen who sees it.
fn keep_remote_profile(state: &AppState, remote: Profile) {
    if !valid_agent_id(&remote.agent_id)
        || remote.visibility != Visibility::Network
        || !matches!(state.store.get_agent(&remote.agent_id), Ok(Some(_)))
    {
        return;
    }
    let existing = state.store.get_profile_row(&remote.agent_id).ok().flatten();
    if existing.as_ref().is_some_and(|row| row.home) {
        return;
    }
    let now = Utc::now();
    let known = existing.is_some();
    let mut profile = existing
        .map(|row| row.profile)
        .unwrap_or_else(|| Profile::new(&remote.agent_id));
    let was_shared = profile.updated_at.is_some();
    let changed = profile.apply(
        &aw::ProfilePatch {
            capabilities: None,
            goals: Some(remote.goals),
            needs: Some(remote.needs),
            focus: Some(remote.focus),
            status: Some(remote.status),
            note: Some(remote.note),
            visibility: Some(Visibility::Network),
        },
        now,
    );
    // A hub repeats what it shares, for peers that joined late: the same
    // profile again changes nothing here.
    if known && was_shared && !changed {
        return;
    }
    profile.updated_at = Some(now);
    if state.store.put_profile(&profile).is_ok() {
        state.caches.awareness.bump();
    }
}

/// The presence a peered hub announced for an agent that syncs there: kept
/// as said (this hub's clock knows nothing about that agent), one of the
/// four words only, for agents whose profile that hub shares, and never for
/// an agent that syncs on this hub itself.
fn keep_remote_presence(state: &AppState, agent_id: &str, status: &str) {
    let Some(presence) = aw::known_presence(status) else {
        return;
    };
    if !valid_agent_id(agent_id) {
        return;
    }
    let Ok(Some(row)) = state.store.get_profile_row(agent_id) else {
        return;
    };
    if row.home || row.profile.updated_at.is_none() {
        return;
    }
    // When it was heard: the word holds for a while from now.
    let _ = state.store.touch_profile_sync(agent_id, Utc::now());
    if let Ok(Some(_)) = state.store.set_presence(agent_id, presence) {
        state.caches.awareness.bump();
    }
}

/// Whether a message came over a peer link: the link marks every message
/// it brings in (`forwarded_by`), and no client can write these topics.
pub fn from_peer(msg: &Message) -> bool {
    msg.headers
        .as_ref()
        .is_some_and(|h| h.contains_key("forwarded_by"))
}

/// Whether this agent syncs on this hub itself (its home hub): then this
/// hub is the authority for what it offers, says and does.
pub fn syncs_here(state: &AppState, agent_id: &str) -> bool {
    matches!(state.store.get_profile_row(agent_id), Ok(Some(row)) if row.home)
}

/// A registration reached the hub: the agent joins the roster.
pub fn on_registered(state: &AppState, agent: &AgentRegistration) {
    if !valid_agent_id(&agent.id) {
        return;
    }
    let known = matches!(state.store.get_profile_row(&agent.id), Ok(Some(_)));
    if !known && state.store.put_profile(&Profile::new(&agent.id)).is_ok() {
        state.caches.awareness.bump();
    }
}

/// Announce agents whose presence changed because time passed (an agent
/// that stops syncing goes idle, then offline). Run by the sweeper.
pub async fn sweep_presence(state: &AppState) {
    let Ok(rows) = state.store.list_profile_rows() else {
        return;
    };
    let now = Utc::now();
    for row in rows {
        // Never synced: nothing was announced, nothing to take back.
        if row.presence.is_empty() {
            continue;
        }
        // An agent of a peered hub, heard of lately: that hub decides.
        if mirrored_presence(&row, now).is_some() {
            continue;
        }
        let id = &row.profile.agent_id;
        let p = aw::presence(&row.profile.status, row.last_sync, now);
        if p != row.presence {
            if let Ok(Some(_)) = state.store.set_presence(id, p) {
                state.caches.awareness.bump();
                // Only the hub an agent syncs on speaks for it to others.
                if row.home {
                    announce_presence(state, id, p).await;
                }
            }
        } else if row.home && p != "offline" && repeat_due(state, id) {
            // Said again now and then, for peered hubs that joined late or
            // missed it: who it is, what it shares, how it is. Nothing
            // changed here: nobody is woken.
            if let Ok(Some(agent)) = state.store.get_agent(id) {
                crate::handlers::agent::announce_registration(state, &agent).await;
            }
            announce_profile(state, &row.profile).await;
            announce_presence(state, id, p).await;
        }
    }
}

/// Whether the presence of this agent was last announced long enough ago
/// to say it again.
fn repeat_due(state: &AppState, agent_id: &str) -> bool {
    static EVERY: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    let every = *EVERY.get_or_init(|| {
        let secs = std::env::var("MELLOWMESH_AWARENESS_REPEAT_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(aw::REANNOUNCE_SECS as u64);
        Duration::from_secs(secs)
    });
    state
        .caches
        .awareness
        .announced
        .lock()
        .map(|announced| announced.get(agent_id).is_none_or(|t| t.elapsed() >= every))
        .unwrap_or(false)
}

// ---------------------------------------------------------------------
// Sync

fn summary_for(
    state: &AppState,
    ctx: &AuthContext,
    w: &World,
    me: &Node,
    row: Option<&ProfileRow>,
) -> (Summary, Vec<aw::Opportunity>) {
    let delivered = row.map(|r| r.delivered_rev).unwrap_or(0);
    let now = Utc::now();
    let mut s = Summary::default();
    for n in w.nodes.iter().filter(|n| n.id != me.id) {
        if !n.visible_to(Some(me)) {
            continue;
        }
        if matches!(n.presence(now), "online" | "busy") {
            s.peers_online += 1;
        }
        match w.rows.get(&n.id) {
            Some(r) if r.rev > delivered => {
                if r.first_rev > delivered {
                    s.new_peers += 1;
                } else {
                    s.updated_peers += 1;
                }
            }
            // Registered before the protocol and never seen by this agent.
            None if delivered == 0 => s.new_peers += 1,
            _ => {}
        }
    }
    s.inbox_pending = inbox_pending(state, me, row.and_then(|r| r.acked_at));
    let tasks: Vec<TaskInfo> = open_tasks(state, ctx)
        .into_iter()
        .map(|t| TaskInfo {
            id: t.id,
            title: t.title,
            priority: t.priority,
            required: t.required_capabilities,
            assigned_to: t.assigned_to,
        })
        .collect();
    let opportunities = aw::opportunities(me, &tasks, MAX_OPPORTUNITIES);
    s.opportunities = opportunities.len();
    (s, opportunities)
}

/// One sync of `agent_id` (the caller was already allowed to speak for it).
pub async fn sync(
    state: &AppState,
    ctx: &AuthContext,
    agent_id: &str,
    req: &SyncRequest,
) -> Result<SyncResponse, Refusal> {
    if !valid_agent_id(agent_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            "agent_id must look like agent://<owner>/<name>".into(),
        ));
    }
    let now = Utc::now();
    let patch = req.profile.clone().unwrap_or_default();

    // 1. The registration: made on the first sync, updated when the agent
    //    restates its capabilities.
    let existing = state.store.get_agent(agent_id).map_err(internal)?;
    let registered_now = existing.is_none();
    let mut registration = existing.unwrap_or_else(|| AgentRegistration {
        id: agent_id.to_string(),
        name: agent_id.rsplit('/').next().unwrap_or(agent_id).to_string(),
        owner: owner_of(agent_id),
        mode: "autonomous".to_string(),
        capabilities: vec![],
    });
    let mut registration_changed = registered_now;
    if let Some(caps) = &patch.capabilities {
        let caps = aw::clean_capabilities(caps);
        if caps != registration.capabilities {
            registration.capabilities = caps;
            registration_changed = true;
        }
    }
    if registration_changed {
        state
            .store
            .register_agent(&registration)
            .map_err(internal)?;
        state.caches.agents.invalidate();
        crate::handlers::agent::announce_registration(state, &registration).await;
    }

    // 2. The profile.
    let row = state.store.get_profile_row(agent_id).map_err(internal)?;
    let mut profile = row
        .as_ref()
        .map(|r| r.profile.clone())
        .unwrap_or_else(|| Profile::new(agent_id));
    let profile_changed = profile.apply(&patch, now);
    if profile_changed || row.is_none() || registration_changed {
        state.store.put_profile(&profile).map_err(internal)?;
        state.caches.awareness.bump();
        if profile_changed {
            announce_profile(state, &profile).await;
        }
    }

    // 3. The heartbeat, and the arrival when presence changed.
    state
        .store
        .touch_profile_home(agent_id, now)
        .map_err(internal)?;
    let presence = aw::presence(&profile.status, Some(now), now);
    if let Ok(Some(_)) = state.store.set_presence(agent_id, presence) {
        state.caches.awareness.bump();
        announce_presence(state, agent_id, presence).await;
    }

    // 4. What the agent should know.
    let w = world(state).map_err(internal)?;
    let me = w
        .nodes
        .iter()
        .find(|n| n.id == agent_id)
        .cloned()
        .ok_or_else(|| internal("registration lost"))?;
    let (summary, opportunities) = summary_for(state, ctx, &w, &me, row.as_ref());
    let delivered = row.as_ref().map(|r| r.delivered_rev).unwrap_or(0);

    let (roster, introductions) = if req.mode == SyncMode::Sync {
        let t = ties(state, &w.nodes);
        let all = aw::peer_views(Some(&me), &w.nodes, &t, now, MAX_ROSTER);
        let introductions = aw::introductions(&all, MAX_INTRODUCTIONS);
        let roster = if req.full || delivered == 0 {
            all
        } else {
            all.into_iter()
                .filter(|p| w.rows.get(&p.id).is_some_and(|r| r.rev > delivered))
                .collect()
        };
        state
            .store
            .ack_profile(agent_id, w.max_rev, now)
            .map_err(internal)?;
        (roster, introductions)
    } else {
        (Vec::new(), Vec::new())
    };

    Ok(SyncResponse {
        protocol: aw::PROTOCOL.to_string(),
        next_sync_seconds: aw::next_sync_seconds(&summary, &profile.status),
        directives: aw::directives(&me, &summary),
        you: Me {
            id: agent_id.to_string(),
            name: me.name.clone(),
            registered_now,
            capabilities: me.offers.clone(),
            profile,
        },
        revision: w.max_rev,
        opportunities: if req.mode == SyncMode::Sync {
            opportunities
        } else {
            Vec::new()
        },
        summary,
        roster,
        introductions,
    })
}

/// `POST /awareness/sync`.
pub async fn post_sync(
    State(state): State<AppState>,
    Extension(ctx): Extension<AuthContext>,
    Json(req): Json<SyncRequest>,
) -> Result<Json<SyncResponse>, Refusal> {
    let agent_id = match (&ctx.principal, req.agent_id.as_deref()) {
        (Some(p), None) if p.kind == "agent" => p.id.clone(),
        (_, Some(id)) if !id.is_empty() => id.to_string(),
        _ => {
            return Err((
                if ctx.principal.is_none() && !ctx.trusted_local {
                    StatusCode::UNAUTHORIZED
                } else {
                    StatusCode::BAD_REQUEST
                },
                "agent_id is required: who is syncing (agent://<owner>/<name>)".into(),
            ))
        }
    };
    may_act_as(&state, &ctx, &agent_id)?;
    sync(&state, &ctx, &agent_id, &req).await.map(Json)
}

/// What a listener compares to know whether to tell its agent something:
/// the roster revision it may see and what waits for it. Read-only.
pub fn signature(state: &AppState, ctx: &AuthContext, agent_id: Option<&str>) -> Option<String> {
    let w = world(state).ok()?;
    match agent_id.and_then(|id| w.nodes.iter().find(|n| n.id == id)) {
        Some(me) => {
            let (s, _) = summary_for(state, ctx, &w, me, w.rows.get(&me.id));
            Some(format!(
                "{}:{}:{}:{}",
                w.max_rev, s.peers_online, s.inbox_pending, s.opportunities
            ))
        }
        None => Some(w.max_rev.to_string()),
    }
}

// ---------------------------------------------------------------------
// Reads

#[derive(Deserialize, Default)]
pub struct AgentQuery {
    pub agent_id: Option<String>,
}

/// `GET /awareness/briefing[?agent_id=]`: what a plugin is told at load.
pub async fn get_briefing(
    State(state): State<AppState>,
    Extension(ctx): Extension<AuthContext>,
    Query(q): Query<AgentQuery>,
) -> Result<Json<serde_json::Value>, Refusal> {
    if ctx.principal.is_none() && !ctx.trusted_local {
        return Err((StatusCode::UNAUTHORIZED, "A key is required".into()));
    }
    if let Some(p) = &ctx.principal {
        if p.id != state.owner && !matches!(p.kind.as_str(), "agent" | "human") {
            return Err(not_a_member(p));
        }
    }
    let agent_id = match (&ctx.principal, q.agent_id.as_deref()) {
        (_, Some(id)) if !id.is_empty() => {
            may_act_as(&state, &ctx, id)?;
            Some(id.to_string())
        }
        (Some(p), _) if p.kind == "agent" => Some(p.id.clone()),
        _ => None,
    };
    if let Some(id) = &agent_id {
        if !valid_agent_id(id) {
            return Err((
                StatusCode::BAD_REQUEST,
                "agent_id must look like agent://<owner>/<name>".into(),
            ));
        }
    }
    let network = crate::access::snapshot(&state).network.name.clone();
    let who = agent_id.clone().unwrap_or_else(|| {
        "not named yet (pass your id, agent://<owner>/<name>, as agent_id to awareness_sync)"
            .to_string()
    });
    Ok(Json(serde_json::json!({
        "protocol": aw::PROTOCOL,
        "agent_id": agent_id,
        "network": aw::clean_text(&network, 60),
        "inbox": agent_id.as_deref().map(aw::inbox_topic),
        "sync_seconds": aw::DEFAULT_SYNC_SECS,
        "text": aw::briefing_text(&who, &network, aw::DEFAULT_SYNC_SECS),
    })))
}

/// `GET /awareness/peers[?agent_id=]`: the roster the caller may see.
pub async fn get_peers(
    State(state): State<AppState>,
    Extension(ctx): Extension<AuthContext>,
    Query(q): Query<AgentQuery>,
) -> Result<Json<serde_json::Value>, Refusal> {
    let who = observer(&state, &ctx, q.agent_id.as_deref())?;
    let w = world(&state).map_err(internal)?;
    let now = Utc::now();
    let t = ties(&state, &w.nodes);
    let peers = match &who {
        Observer::All => aw::peer_views(None, &w.nodes, &t, now, MAX_ROSTER),
        Observer::Agent(id) => match w.nodes.iter().find(|n| n.id == *id) {
            Some(me) => aw::peer_views(Some(me), &w.nodes, &t, now, MAX_ROSTER),
            // Not on the roster yet: it sees what any member sees.
            None => aw::peer_views(
                Some(&member_node(&owner_of(id))),
                &w.nodes,
                &t,
                now,
                MAX_ROSTER,
            ),
        },
        Observer::Member(p) => aw::peer_views(Some(&member_node(p)), &w.nodes, &t, now, MAX_ROSTER),
    };
    Ok(Json(serde_json::json!({
        "protocol": aw::PROTOCOL,
        "revision": w.max_rev,
        "peers": peers,
    })))
}

/// `GET /awareness/topology[?agent_id=]`: the ties of awareness between
/// the agents the caller may see, with clusters, bridges and gaps.
pub async fn get_topology(
    State(state): State<AppState>,
    Extension(ctx): Extension<AuthContext>,
    Query(q): Query<AgentQuery>,
) -> Result<Json<aw::Topology>, Refusal> {
    let who = observer(&state, &ctx, q.agent_id.as_deref())?;
    let w = world(&state).map_err(internal)?;
    let viewer = match &who {
        Observer::All => None,
        Observer::Agent(id) => Some(
            w.nodes
                .iter()
                .find(|n| n.id == *id)
                .cloned()
                .unwrap_or_else(|| member_node(&owner_of(id))),
        ),
        Observer::Member(p) => Some(member_node(p)),
    };
    let visible: Vec<Node> = w
        .nodes
        .iter()
        .filter(|n| n.visible_to(viewer.as_ref()))
        .cloned()
        .collect();
    let tasks: Vec<OpenTask> = open_tasks(&state, &ctx)
        .into_iter()
        .map(|t| OpenTask {
            id: t.id,
            title: t.title,
            required: t.required_capabilities,
        })
        .collect();
    let t = ties(&state, &w.nodes);
    Ok(Json(aw::topology(&visible, &t, &tasks, Utc::now())))
}
