//! Awareness profiles: what each agent says about itself (goals, needs,
//! focus, availability) and where the hub stands with it.
//!
//! One row per agent. `rev` is the hub's roster revision at the row's last
//! change (a profile edit, a registration, an agent going away); a `sync`
//! hands an agent the rows newer than `delivered_rev`, then moves it.

use crate::sqlite::Store;
use chrono::{DateTime, Utc};
use mellowmesh_core::awareness::Profile;
use rusqlite::params;

/// A profile with the hub's bookkeeping.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileRow {
    pub profile: Profile,
    pub rev: u64,
    pub last_sync: Option<DateTime<Utc>>,
    /// The roster revision this agent was last handed.
    pub delivered_rev: u64,
    /// The revision at which the profile first appeared (a peer is *new*
    /// to an agent that was last handed an older revision).
    pub first_rev: u64,
    /// When the agent last took the changes (a `sync`, not a `beat`).
    pub acked_at: Option<DateTime<Utc>>,
    /// The presence last announced to the network (`online`, `idle`, ...).
    pub presence: String,
    /// The agent synced on this hub itself: this hub is the authority for
    /// its profile, and a peered hub's announcement never replaces it.
    pub home: bool,
}

fn row_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<ProfileRow>> {
    let json: String = row.get(1)?;
    let Ok(profile) = serde_json::from_str::<Profile>(&json) else {
        return Ok(None);
    };
    let last_sync: Option<String> = row.get(3)?;
    let acked_at: Option<String> = row.get(6)?;
    let parse = |s: Option<String>| {
        s.and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|t| t.with_timezone(&Utc))
    };
    Ok(Some(ProfileRow {
        profile,
        rev: row.get::<_, i64>(2)?.max(0) as u64,
        last_sync: parse(last_sync),
        delivered_rev: row.get::<_, i64>(4)?.max(0) as u64,
        first_rev: row.get::<_, i64>(5)?.max(0) as u64,
        acked_at: parse(acked_at),
        presence: row.get(7)?,
        home: row.get::<_, i64>(8)? != 0,
    }))
}

const COLUMNS: &str =
    "agent_id, profile, rev, last_sync, delivered_rev, first_rev, acked_at, presence, home";

impl Store {
    pub fn get_profile_row(&self, agent_id: &str) -> anyhow::Result<Option<ProfileRow>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM agent_profiles WHERE agent_id = ?1"
        ))?;
        let mut rows = stmt.query(params![agent_id])?;
        match rows.next()? {
            Some(r) => Ok(row_from(r)?),
            None => Ok(None),
        }
    }

    pub fn list_profile_rows(&self) -> anyhow::Result<Vec<ProfileRow>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM agent_profiles"))?;
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            if let Some(p) = row_from(r)? {
                out.push(p);
            }
        }
        Ok(out)
    }

    /// The newest roster revision (0 when nothing exists yet).
    pub fn max_profile_rev(&self) -> anyhow::Result<u64> {
        let conn = self.conn()?;
        let n: i64 = conn.query_row(
            "SELECT COALESCE(MAX(rev), 0) FROM agent_profiles",
            [],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u64)
    }

    /// Store a profile and move it to a new roster revision (returned).
    /// `last_sync` and `delivered_rev` of an existing row are kept.
    pub fn put_profile(&self, profile: &Profile) -> anyhow::Result<u64> {
        let conn = self.conn()?;
        let json = serde_json::to_string(profile)?;
        conn.execute(
            "INSERT INTO agent_profiles (agent_id, profile, rev, first_rev)
             VALUES (?1, ?2,
                (SELECT COALESCE(MAX(rev), 0) + 1 FROM agent_profiles),
                (SELECT COALESCE(MAX(rev), 0) + 1 FROM agent_profiles))
             ON CONFLICT(agent_id) DO UPDATE SET
                profile = excluded.profile,
                rev = excluded.rev",
            params![profile.agent_id, json],
        )?;
        let rev: i64 = conn.query_row(
            "SELECT rev FROM agent_profiles WHERE agent_id = ?1",
            params![profile.agent_id],
            |r| r.get(0),
        )?;
        Ok(rev.max(0) as u64)
    }

    /// Record a heartbeat without changing the roster.
    pub fn touch_profile_sync(&self, agent_id: &str, at: DateTime<Utc>) -> anyhow::Result<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE agent_profiles SET last_sync = ?2 WHERE agent_id = ?1",
            params![agent_id, at.to_rfc3339()],
        )?;
        Ok(())
    }

    /// Record a heartbeat the agent sent to this hub itself: from now on
    /// this hub is the authority for its profile (`home`).
    pub fn touch_profile_home(&self, agent_id: &str, at: DateTime<Utc>) -> anyhow::Result<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE agent_profiles SET last_sync = ?2, home = 1 WHERE agent_id = ?1",
            params![agent_id, at.to_rfc3339()],
        )?;
        Ok(())
    }

    /// The agent took the changes up to roster revision `rev`.
    pub fn ack_profile(&self, agent_id: &str, rev: u64, at: DateTime<Utc>) -> anyhow::Result<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE agent_profiles SET delivered_rev = ?2, acked_at = ?3 WHERE agent_id = ?1",
            params![agent_id, rev as i64, at.to_rfc3339()],
        )?;
        Ok(())
    }

    /// Record the presence announced for an agent. When it differs from
    /// the last one, the row moves to a new roster revision (returned), so
    /// peers learn of the arrival or the departure.
    pub fn set_presence(&self, agent_id: &str, presence: &str) -> anyhow::Result<Option<u64>> {
        let conn = self.conn()?;
        let n = conn.execute(
            "UPDATE agent_profiles SET presence = ?2,
                rev = (SELECT COALESCE(MAX(rev), 0) + 1 FROM agent_profiles)
             WHERE agent_id = ?1 AND presence <> ?2",
            params![agent_id, presence],
        )?;
        if n == 0 {
            return Ok(None);
        }
        let rev: i64 = conn.query_row(
            "SELECT rev FROM agent_profiles WHERE agent_id = ?1",
            params![agent_id],
            |r| r.get(0),
        )?;
        Ok(Some(rev.max(0) as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_get_increasing_revisions_and_keep_their_heartbeat() {
        let store = Store::new_in_memory().unwrap();
        let mut a = Profile::new("agent://y/a");
        a.needs = vec!["review".into()];
        let r1 = store.put_profile(&a).unwrap();
        let r2 = store.put_profile(&Profile::new("agent://y/b")).unwrap();
        assert!(r2 > r1);
        let now = Utc::now();
        store.touch_profile_sync("agent://y/a", now).unwrap();
        store.ack_profile("agent://y/a", r2, now).unwrap();
        // Editing the profile moves its revision but keeps the heartbeat.
        a.needs = vec!["testing".into()];
        let r3 = store.put_profile(&a).unwrap();
        assert!(r3 > r2);
        let row = store.get_profile_row("agent://y/a").unwrap().unwrap();
        assert_eq!(row.rev, r3);
        assert_eq!(row.delivered_rev, r2);
        assert_eq!(row.profile.needs, vec!["testing"]);
        assert!(row.last_sync.is_some() && row.acked_at.is_some());
        assert_eq!(
            row.first_rev, r1,
            "a profile keeps the revision it appeared at"
        );
        // Presence moves the revision only when it changes.
        let r4 = store
            .set_presence("agent://y/a", "online")
            .unwrap()
            .unwrap();
        assert!(r4 > r3);
        assert_eq!(store.set_presence("agent://y/a", "online").unwrap(), None);
        assert_eq!(
            store.set_presence("agent://y/none", "online").unwrap(),
            None
        );

        assert_eq!(store.max_profile_rev().unwrap(), r4);
        assert_eq!(store.list_profile_rows().unwrap().len(), 2);
        assert!(store.get_profile_row("agent://y/none").unwrap().is_none());
    }
}
