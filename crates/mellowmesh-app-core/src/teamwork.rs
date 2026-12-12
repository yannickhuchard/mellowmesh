//! "Teamwork": how the helpers of a network work together.
//!
//! The hub's awareness protocol (`awareness/1`, PROTOCOL.md §13) knows who
//! is around, what each helper offers, needs and works toward, and which
//! ties exist between them. This module turns the hub's two read-only
//! answers (`GET /awareness/peers`, `GET /awareness/topology`) into what a
//! shell draws: helpers placed on a canvas (members of a group close to
//! each other), the ties between them with their reasons, the groups, who
//! holds a group together, and what the network lacks.
//!
//! Parsing is lenient (a missing or unknown field never fails) and the
//! layout is deterministic: same input, same picture. Every text here that
//! came from the hub (names, goals, needs, reasons) was written by other
//! parties: shells show it as plain text, never as markup or a card.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;

use crate::error::MeshError;
use crate::identity::{accent_of, short_name, stable_hash, Accent};
use crate::presence::{presence_from_status, Presence};

/// At most this many helpers are laid out (the hub's roster is bounded too).
pub const MAX_TEAMWORK_HELPERS: usize = 500;

/// One helper on the Teamwork canvas.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TeamworkHelper {
    pub id: String,
    pub display_name: String,
    /// Owner URI (`human://…`).
    pub owner: String,
    /// True when the owner is the session's principal.
    pub is_mine: bool,
    /// Presence as the hub observed it.
    pub presence: Presence,
    /// What it can do.
    pub offers: Vec<String>,
    /// What it lacks.
    pub needs: Vec<String>,
    /// What it works toward (active goals only), most important first.
    pub goals: Vec<String>,
    pub note: Option<String>,
    /// Position on the canvas, inside `[0, width] × [0, height]`.
    pub x: f64,
    pub y: f64,
    /// The group it belongs to, if any.
    pub group: Option<u32>,
    /// Its absence would split its group.
    pub holds_group_together: bool,
    /// How many ties it has.
    pub ties: u32,
    pub avatar_seed: u64,
    pub accent: Accent,
}

/// Why two helpers are tied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum TeamworkTieKind {
    /// One offers what the other needs.
    Complements,
    /// They work toward the same thing.
    SharesGoal,
    /// They exchanged notes or tasks lately.
    WorksTogether,
    /// One follows the other's mailbox.
    Follows,
    /// Same owner or same team.
    SameOwner,
    Other,
}

/// A tie between two helpers.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TeamworkTie {
    pub from: String,
    pub to: String,
    /// 0.0 ..= 1.0; draw stronger ties thicker.
    pub strength: f64,
    pub kinds: Vec<TeamworkTieKind>,
    /// Reasons, in the hub's words (built from what the helpers wrote).
    pub why: Vec<String>,
}

/// Helpers that work on the same thing.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TeamworkGroup {
    pub id: u32,
    pub members: Vec<String>,
    /// The words the group has in common.
    pub about: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum TeamworkMissingKind {
    /// A helper needs something nobody (who is here) offers.
    NobodyOffers,
    /// An open task no helper who is here can do.
    NobodyCanDo,
    /// A helper with no tie to any other.
    WorksAlone,
    Other,
}

/// Something the network lacks.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TeamworkMissing {
    pub kind: TeamworkMissingKind,
    /// The need, the task title or the helper's name.
    pub subject: String,
    /// The helper or task concerned (an id).
    pub about: String,
    /// The hub's explanation.
    pub detail: String,
}

/// Everything the Teamwork view draws.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Teamwork {
    pub helpers: Vec<TeamworkHelper>,
    pub ties: Vec<TeamworkTie>,
    pub groups: Vec<TeamworkGroup>,
    pub missing: Vec<TeamworkMissing>,
    pub width: f64,
    pub height: f64,
}

// ---------------------------------------------------------------------
// The hub's answers, read leniently.

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawGoal {
    text: String,
    priority: String,
    status: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawPeer {
    id: String,
    name: String,
    owner: String,
    presence: String,
    offers: Vec<String>,
    needs: Vec<String>,
    goals: Vec<RawGoal>,
    note: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawPeers {
    peers: Vec<RawPeer>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawNode {
    id: String,
    name: String,
    presence: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawEdge {
    a: String,
    b: String,
    weight: f64,
    kinds: Vec<String>,
    why: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawCluster {
    id: u32,
    members: Vec<String>,
    terms: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawGap {
    kind: String,
    subject: String,
    about: String,
    detail: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawTopology {
    nodes: Vec<RawNode>,
    edges: Vec<RawEdge>,
    clusters: Vec<RawCluster>,
    bridges: Vec<String>,
    gaps: Vec<RawGap>,
}

fn presence_of(s: &str) -> Presence {
    presence_from_status(s).unwrap_or(Presence::Offline)
}

fn tie_kind(s: &str) -> TeamworkTieKind {
    match s {
        "complements" => TeamworkTieKind::Complements,
        "shares-goal" => TeamworkTieKind::SharesGoal,
        "collaborates" => TeamworkTieKind::WorksTogether,
        "follows" => TeamworkTieKind::Follows,
        "kin" => TeamworkTieKind::SameOwner,
        _ => TeamworkTieKind::Other,
    }
}

fn missing_kind(s: &str) -> TeamworkMissingKind {
    match s {
        "unserved-need" => TeamworkMissingKind::NobodyOffers,
        "unserved-task" => TeamworkMissingKind::NobodyCanDo,
        "isolated" => TeamworkMissingKind::WorksAlone,
        _ => TeamworkMissingKind::Other,
    }
}

fn priority_rank(p: &str) -> u8 {
    match p {
        "high" => 0,
        "low" => 2,
        _ => 1,
    }
}

fn finite(v: f64, fallback: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        fallback
    }
}

/// Place the helpers: each group around its own centre, the centres around
/// the middle of the canvas, helpers without a group as groups of one.
/// Returns positions keyed by id.
fn layout(
    ids: &[String],
    group_of: &HashMap<String, u32>,
    width: f64,
    height: f64,
) -> HashMap<String, (f64, f64)> {
    // Slots: groups in id order, then loose helpers in id order.
    let mut by_group: BTreeMap<u32, Vec<&String>> = BTreeMap::new();
    let mut loose: Vec<&String> = Vec::new();
    for id in ids {
        match group_of.get(id) {
            Some(g) => by_group.entry(*g).or_default().push(id),
            None => loose.push(id),
        }
    }
    let mut slots: Vec<Vec<&String>> = by_group.into_values().collect();
    loose.sort();
    slots.extend(loose.into_iter().map(|id| vec![id]));
    for s in &mut slots {
        s.sort();
    }

    let side = width.min(height);
    let (cx, cy) = (width / 2.0, height / 2.0);
    let total: usize = slots.iter().map(Vec::len).sum();
    let ring = if slots.len() > 1 { side * 0.31 } else { 0.0 };
    let pad = side * 0.07;
    let mut out = HashMap::new();
    let mut before = 0usize;
    for slot in &slots {
        let n = slot.len();
        // The slot's share of the circle follows its size.
        let mid = (before as f64 + n as f64 / 2.0) / total.max(1) as f64;
        before += n;
        let angle = -std::f64::consts::FRAC_PI_2 + mid * std::f64::consts::TAU;
        let (sx, sy) = (cx + ring * angle.cos(), cy + ring * angle.sin());
        let spread = match (n, slots.len()) {
            (1, _) => 0.0,
            (_, 1) => side * 0.3,
            _ => side * (0.05 + 0.025 * n as f64).min(0.17),
        };
        for (i, id) in slot.iter().enumerate() {
            let a = angle + (i as f64 / n as f64) * std::f64::consts::TAU;
            let x = (sx + spread * a.cos()).clamp(pad, width - pad);
            let y = (sy + spread * a.sin()).clamp(pad, height - pad);
            out.insert((*id).clone(), (x, y));
        }
    }
    out
}

/// Build the Teamwork view from the hub's two answers (JSON text of
/// `GET /awareness/peers` and `GET /awareness/topology`). `me` is the
/// session's principal (`human://…`), `width` × `height` the canvas.
///
/// Pure and deterministic. Fails only when a text is not JSON at all.
#[uniffi::export]
pub fn teamwork_from_json(
    peers_json: String,
    topology_json: String,
    me: String,
    width: f64,
    height: f64,
) -> Result<Teamwork, MeshError> {
    let parse = |what: &str, text: &str| -> Result<serde_json::Value, MeshError> {
        serde_json::from_str(text).map_err(|e| MeshError::invalid(format!("{what}: {e}")))
    };
    Ok(build_teamwork(
        &parse("peers", &peers_json)?,
        &parse("topology", &topology_json)?,
        &me,
        width,
        height,
    ))
}

pub(crate) fn build_teamwork(
    peers: &serde_json::Value,
    topology: &serde_json::Value,
    me: &str,
    width: f64,
    height: f64,
) -> Teamwork {
    let width = finite(width, 800.0);
    let height = finite(height, 600.0);
    let peers: RawPeers = serde_json::from_value(peers.clone()).unwrap_or_default();
    let topo: RawTopology = serde_json::from_value(topology.clone()).unwrap_or_default();

    // The helpers: the roster, completed by any helper only the topology
    // names. Ids are compared case-insensitively.
    let key = |s: &str| s.to_ascii_lowercase();
    let mut seen: HashSet<String> = HashSet::new();
    let mut raw: Vec<RawPeer> = Vec::new();
    for p in peers.peers {
        if !p.id.is_empty() && seen.insert(key(&p.id)) {
            raw.push(p);
        }
    }
    for n in topo.nodes {
        if !n.id.is_empty() && seen.insert(key(&n.id)) {
            raw.push(RawPeer {
                id: n.id,
                name: n.name,
                presence: n.presence,
                ..Default::default()
            });
        }
    }
    raw.sort_by_key(|p| key(&p.id));
    raw.truncate(MAX_TEAMWORK_HELPERS);
    let known: HashSet<String> = raw.iter().map(|p| key(&p.id)).collect();

    let mut groups: Vec<TeamworkGroup> = topo
        .clusters
        .into_iter()
        .map(|c| TeamworkGroup {
            id: c.id,
            members: c
                .members
                .into_iter()
                .filter(|m| known.contains(&key(m)))
                .collect(),
            about: c.terms,
        })
        .filter(|g| g.members.len() > 1)
        .collect();
    groups.sort_by_key(|g| g.id);
    let mut group_of: HashMap<String, u32> = HashMap::new();
    for g in &groups {
        for m in &g.members {
            group_of.entry(key(m)).or_insert(g.id);
        }
    }

    let mut ties: Vec<TeamworkTie> = topo
        .edges
        .into_iter()
        .filter(|e| known.contains(&key(&e.a)) && known.contains(&key(&e.b)) && e.a != e.b)
        .map(|e| TeamworkTie {
            strength: if e.weight.is_finite() {
                e.weight.clamp(0.0, 1.0)
            } else {
                0.0
            },
            kinds: e.kinds.iter().map(|k| tie_kind(k)).collect(),
            why: e.why,
            from: e.a,
            to: e.b,
        })
        .collect();
    ties.sort_by(|x, y| {
        y.strength
            .partial_cmp(&x.strength)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| (&x.from, &x.to).cmp(&(&y.from, &y.to)))
    });
    let mut degree: HashMap<String, u32> = HashMap::new();
    for t in &ties {
        *degree.entry(key(&t.from)).or_default() += 1;
        *degree.entry(key(&t.to)).or_default() += 1;
    }
    let bridges: HashSet<String> = topo.bridges.iter().map(|b| key(b)).collect();

    let ids: Vec<String> = raw.iter().map(|p| key(&p.id)).collect();
    let places = layout(&ids, &group_of, width, height);

    let helpers = raw
        .into_iter()
        .map(|p| {
            let k = key(&p.id);
            let (x, y) = places
                .get(&k)
                .copied()
                .unwrap_or((width / 2.0, height / 2.0));
            let mut goals: Vec<&RawGoal> = p
                .goals
                .iter()
                .filter(|g| !g.text.is_empty() && (g.status.is_empty() || g.status == "active"))
                .collect();
            goals.sort_by_key(|g| priority_rank(&g.priority));
            TeamworkHelper {
                display_name: if p.name.trim().is_empty() {
                    short_name(&p.id)
                } else {
                    p.name.clone()
                },
                is_mine: !p.owner.is_empty() && p.owner.eq_ignore_ascii_case(me),
                presence: presence_of(&p.presence),
                goals: goals.into_iter().map(|g| g.text.clone()).collect(),
                note: Some(p.note.clone()).filter(|n| !n.trim().is_empty()),
                x,
                y,
                group: group_of.get(&k).copied(),
                holds_group_together: bridges.contains(&k),
                ties: degree.get(&k).copied().unwrap_or(0),
                avatar_seed: stable_hash(&p.id),
                accent: accent_of(&p.id),
                owner: p.owner,
                offers: p.offers,
                needs: p.needs,
                id: p.id,
            }
        })
        .collect();

    let missing = topo
        .gaps
        .into_iter()
        .map(|g| TeamworkMissing {
            kind: missing_kind(&g.kind),
            subject: g.subject,
            about: g.about,
            detail: g.detail,
        })
        .collect();

    Teamwork {
        helpers,
        ties,
        groups,
        missing,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> (serde_json::Value, serde_json::Value) {
        let peer = |id: &str, name: &str, presence: &str| {
            json!({ "id": id, "name": name, "owner": "human://demo", "mode": "autonomous",
                    "presence": presence, "offers": ["code.review"], "needs": [],
                    "goals": [
                        { "text": "Later", "priority": "low", "status": "active" },
                        { "text": "Done already", "priority": "high", "status": "done" },
                        { "text": "First", "priority": "high", "status": "active" }
                    ],
                    "focus": [], "awareness": 0.0, "met": false })
        };
        let peers = json!({ "protocol": "awareness/1", "revision": 7, "peers": [
            peer("agent://demo/coder", "coder", "online"),
            peer("agent://demo/reviewer", "reviewer", "busy"),
            peer("agent://demo/tester", "tester", "idle"),
            peer("agent://demo/poet", "poet", "unknown"),
            peer("agent://demo/translator", "", "offline"),
        ]});
        let topology = json!({
            "protocol": "awareness/1",
            "nodes": [ { "id": "agent://demo/coder", "name": "coder", "presence": "online" },
                       { "id": "agent://far/ghost", "name": "ghost", "presence": "idle" } ],
            "edges": [
                { "a": "agent://demo/poet", "b": "agent://demo/translator", "weight": 0.4,
                  "kinds": ["complements"], "why": ["poet needs translation"] },
                { "a": "agent://demo/reviewer", "b": "agent://demo/coder", "weight": 0.65,
                  "kinds": ["complements", "shares-goal", "new-kind"],
                  "why": ["coder needs code review"] },
                { "a": "agent://demo/reviewer", "b": "agent://demo/tester", "weight": 7.0,
                  "kinds": ["collaborates"], "why": [] },
                { "a": "agent://demo/coder", "b": "agent://nowhere/x", "weight": 0.9 }
            ],
            "clusters": [
                { "id": 2, "members": ["agent://demo/poet", "agent://demo/translator"], "terms": [] },
                { "id": 1, "members": ["agent://demo/coder", "agent://demo/reviewer",
                                        "agent://demo/tester"], "terms": ["api", "billing"] }
            ],
            "bridges": ["agent://demo/reviewer"],
            "gaps": [
                { "kind": "unserved-need", "subject": "translation",
                  "about": "agent://demo/poet", "detail": "no agent offers it" },
                { "kind": "isolated", "subject": "ghost", "about": "agent://far/ghost" },
                { "kind": "something-new", "subject": "x" }
            ]
        });
        (peers, topology)
    }

    #[test]
    fn builds_helpers_ties_groups_and_what_is_missing() {
        let (p, t) = sample();
        let tw = build_teamwork(&p, &t, "human://demo", 800.0, 600.0);
        assert_eq!(
            tw.helpers.len(),
            6,
            "roster plus the helper only the map names"
        );
        let get = |id: &str| tw.helpers.iter().find(|h| h.id == id).unwrap();

        let reviewer = get("agent://demo/reviewer");
        assert!(reviewer.holds_group_together);
        assert_eq!(reviewer.presence, Presence::Busy);
        assert_eq!(reviewer.group, Some(1));
        assert_eq!(reviewer.ties, 2);
        assert!(reviewer.is_mine);
        // Active goals only, the most important first.
        assert_eq!(reviewer.goals, vec!["First", "Later"]);

        assert_eq!(get("agent://demo/poet").presence, Presence::Offline);
        assert_eq!(get("agent://demo/translator").display_name, "translator");
        let ghost = get("agent://far/ghost");
        assert_eq!((ghost.group, ghost.ties, ghost.is_mine), (None, 0, false));

        // Ties: strongest first, strength clamped, unknown ends dropped.
        assert_eq!(tw.ties.len(), 3);
        assert_eq!(tw.ties[0].strength, 1.0);
        assert_eq!(tw.ties[0].kinds, vec![TeamworkTieKind::WorksTogether]);
        assert_eq!(
            tw.ties[1].kinds,
            vec![
                TeamworkTieKind::Complements,
                TeamworkTieKind::SharesGoal,
                TeamworkTieKind::Other
            ]
        );
        assert_eq!(tw.ties[1].why, vec!["coder needs code review"]);

        assert_eq!(tw.groups.iter().map(|g| g.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(tw.groups[0].about, vec!["api", "billing"]);

        assert_eq!(
            tw.missing.iter().map(|m| m.kind).collect::<Vec<_>>(),
            [
                TeamworkMissingKind::NobodyOffers,
                TeamworkMissingKind::WorksAlone,
                TeamworkMissingKind::Other
            ]
        );
    }

    #[test]
    fn layout_is_deterministic_bounded_and_keeps_groups_together() {
        let (p, t) = sample();
        let a = build_teamwork(&p, &t, "human://demo", 800.0, 600.0);
        let b = build_teamwork(&p, &t, "human://demo", 800.0, 600.0);
        assert_eq!(a, b);
        for h in &a.helpers {
            assert!(h.x.is_finite() && h.y.is_finite());
            assert!((0.0..=800.0).contains(&h.x) && (0.0..=600.0).contains(&h.y));
        }
        // Nobody sits on top of somebody else.
        for (i, x) in a.helpers.iter().enumerate() {
            for y in &a.helpers[i + 1..] {
                let d = ((x.x - y.x).powi(2) + (x.y - y.y).powi(2)).sqrt();
                assert!(d > 20.0, "{} and {} overlap ({d})", x.id, y.id);
            }
        }
        // Members of a group are closer to each other than to another group.
        let at = |id: &str| {
            let h = a.helpers.iter().find(|h| h.id == id).unwrap();
            (h.x, h.y)
        };
        let dist =
            |p: (f64, f64), q: (f64, f64)| ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
        let inside = dist(at("agent://demo/coder"), at("agent://demo/reviewer"));
        let across = dist(at("agent://demo/coder"), at("agent://demo/poet"));
        assert!(inside < across, "{inside} !< {across}");
    }

    #[test]
    fn empty_broken_and_odd_inputs_never_fail() {
        let none = build_teamwork(&json!({}), &json!({}), "human://demo", 0.0, f64::NAN);
        assert!(none.helpers.is_empty() && none.ties.is_empty());
        assert_eq!((none.width, none.height), (800.0, 600.0));

        // Wrong shapes fall back to nothing rather than an error.
        let odd = build_teamwork(
            &json!({ "peers": "nope" }),
            &json!([1, 2, 3]),
            "human://demo",
            400.0,
            400.0,
        );
        assert!(odd.helpers.is_empty());

        // One helper alone sits in the middle.
        let one = build_teamwork(
            &json!({ "peers": [{ "id": "agent://a/solo" }] }),
            &json!({}),
            "human://a",
            400.0,
            300.0,
        );
        assert_eq!((one.helpers[0].x, one.helpers[0].y), (200.0, 150.0));
        assert_eq!(one.helpers[0].display_name, "solo");

        assert!(teamwork_from_json("{".into(), "{}".into(), "human://a".into(), 1.0, 1.0).is_err());
        let ok =
            teamwork_from_json("{}".into(), "{}".into(), "human://a".into(), 100.0, 100.0).unwrap();
        assert!(ok.helpers.is_empty());
    }

    #[test]
    fn many_helpers_stay_inside_the_canvas() {
        let peers: Vec<_> = (0..120)
            .map(|i| json!({ "id": format!("agent://o/h{i:03}"), "presence": "online" }))
            .collect();
        let clusters: Vec<_> = (0..6)
            .map(|c| {
                json!({ "id": c + 1, "members":
                    (0..15).map(|i| format!("agent://o/h{:03}", c * 15 + i)).collect::<Vec<_>>() })
            })
            .collect();
        let tw = build_teamwork(
            &json!({ "peers": peers }),
            &json!({ "clusters": clusters }),
            "human://o",
            360.0,
            640.0,
        );
        assert_eq!(tw.helpers.len(), 120);
        assert!(tw
            .helpers
            .iter()
            .all(|h| (0.0..=360.0).contains(&h.x) && (0.0..=640.0).contains(&h.y)));
    }
}
