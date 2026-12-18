use crate::Store;
use chrono::{SecondsFormat, Utc};
use mellowmesh_core::task::{Task, DEFAULT_LEASE_SECONDS};
use rusqlite::params;

/// Outcome of a claim attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimOutcome {
    /// The claim (or re-claim by the same agent) succeeded.
    Claimed { lease_expires_at: String },
    /// The task is already claimed by another agent whose lease has not expired.
    Conflict { held_by: String },
    /// No task exists with the given id.
    NotFound,
    /// The task is not claimable (e.g. already completed or cancelled).
    NotClaimable { status: String },
}

/// Longest claim lease accepted, in seconds (one day). Longer requested
/// leases are clamped to this value.
pub const MAX_LEASE_SECONDS: u64 = 86_400;

/// Clamps a requested lease to [`MAX_LEASE_SECONDS`]; the result always fits
/// in an `i64`.
fn cap_lease(lease_seconds: u64) -> i64 {
    lease_seconds.min(MAX_LEASE_SECONDS) as i64
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

const TASK_COLUMNS: &str = "id, title, description, created_from, created_by, status, priority, topics, required_capabilities, assigned_to, claimed_by, deadline, artifacts, decisions, parent_id, lease_seconds, claim_expires_at, depends_on, team, created_at, claimed_at, started_at, completed_at, blocked_from";

fn task_from_row(row: &rusqlite::Row) -> rusqlite::Result<Task> {
    let topics_str: String = row.get(7)?;
    let caps_str: String = row.get(8)?;
    let artifacts_str: String = row.get(12)?;
    let decisions_str: String = row.get(13)?;
    let lease_seconds: Option<i64> = row.get(15)?;
    let depends_on: Option<String> = row.get(17)?;

    Ok(Task {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        created_from: row.get(3)?,
        created_by: row.get(4)?,
        status: row.get(5)?,
        priority: row.get(6)?,
        topics: serde_json::from_str(&topics_str).unwrap_or_default(),
        required_capabilities: serde_json::from_str(&caps_str).unwrap_or_default(),
        assigned_to: row.get(9)?,
        claimed_by: row.get(10)?,
        deadline: row.get(11)?,
        artifacts: serde_json::from_str(&artifacts_str).unwrap_or_default(),
        decisions: serde_json::from_str(&decisions_str).unwrap_or_default(),
        parent_id: row.get(14)?,
        lease_seconds: lease_seconds.map(|v| v as u64),
        claim_expires_at: row.get(16)?,
        depends_on: depends_on
            .and_then(|d| serde_json::from_str(&d).ok())
            .unwrap_or_default(),
        team: row.get(18)?,
        created_at: row.get(19)?,
        claimed_at: row.get(20)?,
        started_at: row.get(21)?,
        completed_at: row.get(22)?,
        blocked_from: row.get(23)?,
    })
}

impl Store {
    pub fn insert_task(&self, task: &Task) -> anyhow::Result<()> {
        let conn = self.conn()?;
        let topics_json = serde_json::to_string(&task.topics)?;
        let caps_json = serde_json::to_string(&task.required_capabilities)?;
        let artifacts_json = serde_json::to_string(&task.artifacts)?;
        let decisions_json = serde_json::to_string(&task.decisions)?;

        conn.execute(
            &format!(
                "INSERT INTO tasks ({TASK_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)"
            ),
            params![
                task.id,
                task.title,
                task.description,
                task.created_from,
                task.created_by,
                task.status,
                task.priority,
                topics_json,
                caps_json,
                task.assigned_to,
                task.claimed_by,
                task.deadline,
                artifacts_json,
                decisions_json,
                task.parent_id,
                task.lease_seconds.map(cap_lease),
                task.claim_expires_at,
                serde_json::to_string(&task.depends_on)?,
                task.team,
                task.created_at,
                task.claimed_at,
                task.started_at,
                task.completed_at,
                task.blocked_from
            ],
        )?;
        Ok(())
    }

    /// Write every mutable field of `task` (status, assignment, priority,
    /// dependencies, team, text, lifecycle timestamps, claim), but only if
    /// its stored status is still `expected_status`. Returns `false` when
    /// the task changed concurrently (or does not exist).
    pub fn update_task_if_status(
        &self,
        task: &Task,
        expected_status: &str,
    ) -> anyhow::Result<bool> {
        let conn = self.conn()?;
        let n = conn.execute(
            "UPDATE tasks SET title = ?2, description = ?3, status = ?4, priority = ?5,
                assigned_to = ?6, claimed_by = ?7, claim_expires_at = ?8, depends_on = ?9,
                team = ?10, claimed_at = ?11, started_at = ?12, completed_at = ?13,
                blocked_from = ?14, topics = ?16, decisions = ?17
             WHERE id = ?1 AND status = ?15",
            params![
                task.id,
                task.title,
                task.description,
                task.status,
                task.priority,
                task.assigned_to,
                task.claimed_by,
                task.claim_expires_at,
                serde_json::to_string(&task.depends_on)?,
                task.team,
                task.claimed_at,
                task.started_at,
                task.completed_at,
                task.blocked_from,
                expected_status,
                serde_json::to_string(&task.topics)?,
                serde_json::to_string(&task.decisions)?
            ],
        )?;
        Ok(n > 0)
    }

    pub fn get_task(&self, id: &str) -> anyhow::Result<Option<Task>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(&format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = ?1"))?;
        let mut rows = stmt.query(params![id])?;

        if let Some(row) = rows.next()? {
            Ok(Some(task_from_row(row)?))
        } else {
            Ok(None)
        }
    }

    pub fn list_tasks(&self) -> anyhow::Result<Vec<Task>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(&format!("SELECT {TASK_COLUMNS} FROM tasks"))?;
        let rows = stmt.query_map([], task_from_row)?;

        let mut tasks = Vec::new();
        for r in rows {
            tasks.push(r?);
        }
        Ok(tasks)
    }

    /// Attempt to claim a task atomically.
    ///
    /// A claim succeeds when the task is `open`, when its previous claim lease
    /// has expired, or when the same agent re-claims (which renews the lease).
    /// A task claimed by another agent with an unexpired lease is a conflict.
    pub fn claim_task(
        &self,
        id: &str,
        claimed_by: &str,
        lease_seconds: Option<u64>,
    ) -> anyhow::Result<ClaimOutcome> {
        let conn = self.conn()?;
        let lease = cap_lease(lease_seconds.unwrap_or(DEFAULT_LEASE_SECONDS));
        let now = now_rfc3339();
        let expires_at = chrono::Duration::try_seconds(lease)
            .and_then(|d| Utc::now().checked_add_signed(d))
            .ok_or_else(|| anyhow::anyhow!("invalid lease duration"))?
            .to_rfc3339_opts(SecondsFormat::Secs, true);

        let updated = conn.execute(
            // A re-claim by the current holder renews the lease and keeps
            // its claim time and `in_progress` state; a new holder starts
            // fresh. (SET expressions see the row's previous values.)
            "UPDATE tasks SET
                 status = CASE WHEN claimed_by = ?2 AND status = 'in_progress' THEN 'in_progress' ELSE 'claimed' END,
                 claimed_at = CASE WHEN claimed_by = ?2 AND claimed_at IS NOT NULL THEN claimed_at ELSE ?5 END,
                 started_at = CASE WHEN claimed_by = ?2 THEN started_at ELSE NULL END,
                 claimed_by = ?2, lease_seconds = ?3, claim_expires_at = ?4,
                 released_from = NULL
             WHERE id = ?1 AND (
                 status = 'open'
                 OR claimed_by = ?2
                 OR (status IN ('claimed', 'in_progress') AND claim_expires_at IS NOT NULL AND claim_expires_at < ?5)
             ) AND status NOT IN ('completed', 'cancelled', 'failed', 'blocked')",
            params![id, claimed_by, lease, expires_at, now],
        )?;

        if updated > 0 {
            return Ok(ClaimOutcome::Claimed {
                lease_expires_at: expires_at,
            });
        }

        drop(conn);
        match self.get_task(id)? {
            None => Ok(ClaimOutcome::NotFound),
            Some(task) => {
                if task.status == "claimed" || task.status == "in_progress" {
                    Ok(ClaimOutcome::Conflict {
                        held_by: task.claimed_by.unwrap_or_default(),
                    })
                } else {
                    Ok(ClaimOutcome::NotClaimable {
                        status: task.status,
                    })
                }
            }
        }
    }

    /// Extend the claim lease of a task held by `agent_id`. Returns `true` if
    /// a lease was renewed. Used as the heartbeat path: publishing progress
    /// on `_task.<id>.progress` renews the publisher's lease.
    pub fn renew_claim(&self, id: &str, agent_id: &str) -> anyhow::Result<bool> {
        let conn = self.conn()?;
        let updated = conn.execute(
            "UPDATE tasks
             SET claim_expires_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '+' || COALESCE(lease_seconds, ?3) || ' seconds')
             WHERE id = ?1 AND claimed_by = ?2 AND status IN ('claimed', 'in_progress')",
            params![id, agent_id, DEFAULT_LEASE_SECONDS as i64],
        )?;
        Ok(updated > 0)
    }

    /// Release every claimed task whose lease expired before `now`. Each
    /// released task returns to `open` with its claim cleared; the holder is
    /// remembered as `released_from` until someone claims the task, so it can
    /// still close work it finished meanwhile (see
    /// [`Store::complete_released_task`]). Returns the released tasks so the
    /// caller can announce them on the fabric.
    pub fn release_expired_claims(&self) -> anyhow::Result<Vec<Task>> {
        let now = now_rfc3339();
        let conn = self.conn()?;

        let expired: Vec<Task> = {
            let mut stmt = conn.prepare(&format!(
                "SELECT {TASK_COLUMNS} FROM tasks
                 WHERE status IN ('claimed', 'in_progress') AND claim_expires_at IS NOT NULL AND claim_expires_at < ?1"
            ))?;
            let rows = stmt.query_map(params![now], task_from_row)?;
            let mut tasks = Vec::new();
            for r in rows {
                tasks.push(r?);
            }
            tasks
        };

        // Only report a task as reclaimed if this UPDATE actually released it.
        // A concurrent heartbeat may renew the lease between the SELECT above
        // and the UPDATE below; the row-count guard prevents announcing a
        // reclaim (and firing a notification) for a task still validly held.
        let mut released = Vec::with_capacity(expired.len());
        for task in expired {
            let n = conn.execute(
                "UPDATE tasks SET status = 'open', released_from = claimed_by, claimed_by = NULL,
                     claim_expires_at = NULL, claimed_at = NULL, started_at = NULL
                 WHERE id = ?1 AND status IN ('claimed', 'in_progress') AND claim_expires_at IS NOT NULL AND claim_expires_at < ?2",
                params![task.id, now],
            )?;
            if n > 0 {
                released.push(task);
            }
        }
        Ok(released)
    }

    /// Complete a task on behalf of the agent whose lease on it lapsed, as
    /// long as nobody claimed it since: an agent waiting on a peer (a review,
    /// a dependency) may outlive its lease and still finish the work. The
    /// task is credited to that agent. Returns `true` when this call
    /// completed it.
    pub fn complete_released_task(&self, id: &str, agent_id: &str) -> anyhow::Result<bool> {
        let conn = self.conn()?;
        let updated = conn.execute(
            "UPDATE tasks SET status = 'completed', claimed_by = ?2, released_from = NULL,
                 claim_expires_at = NULL, completed_at = ?3
             WHERE id = ?1 AND status = 'open' AND claimed_by IS NULL AND released_from = ?2",
            params![id, agent_id, now_rfc3339()],
        )?;
        Ok(updated > 0)
    }

    /// Mark a task completed. Only a task that is not already in a terminal
    /// state is affected; returns `true` when this call completed it.
    pub fn complete_task(&self, id: &str) -> anyhow::Result<bool> {
        let conn = self.conn()?;
        let updated = conn.execute(
            "UPDATE tasks SET status = 'completed', claim_expires_at = NULL, completed_at = ?2
             WHERE id = ?1 AND status NOT IN ('completed', 'cancelled', 'failed')",
            params![id, now_rfc3339()],
        )?;
        Ok(updated > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_task(id: &str, lease_seconds: Option<u64>) -> Task {
        Task {
            id: id.to_string(),
            title: "t".to_string(),
            description: None,
            created_from: None,
            created_by: "human://test".to_string(),
            status: "open".to_string(),
            priority: "low".to_string(),
            topics: vec![],
            required_capabilities: vec![],
            assigned_to: None,
            claimed_by: None,
            deadline: None,
            artifacts: vec![],
            decisions: vec![],
            parent_id: None,
            lease_seconds,
            claim_expires_at: None,
            ..Default::default()
        }
    }

    /// Expire the current claim on `id` without waiting for the clock.
    fn expire_claim(store: &Store, id: &str) {
        store
            .conn()
            .unwrap()
            .execute(
                "UPDATE tasks SET claim_expires_at = '2000-01-01T00:00:00Z' WHERE id = ?1",
                params![id],
            )
            .unwrap();
    }

    #[test]
    fn a_lapsed_holder_may_still_complete_until_someone_claims() {
        let store = Store::new_in_memory().unwrap();
        let author = "agent://demo/haiku";
        store.insert_task(&open_task("task_a", None)).unwrap();
        store.claim_task("task_a", author, None).unwrap();
        expire_claim(&store, "task_a");
        assert_eq!(store.release_expired_claims().unwrap().len(), 1);

        // A stranger cannot use the lapsed claim; the author can, and is credited.
        assert!(!store
            .complete_released_task("task_a", "agent://demo/opus")
            .unwrap());
        assert!(store.complete_released_task("task_a", author).unwrap());
        let task = store.get_task("task_a").unwrap().unwrap();
        assert_eq!(task.status, "completed");
        assert_eq!(task.claimed_by.as_deref(), Some(author));
        assert!(task.completed_at.is_some());

        // Once another agent claims the released task, the author's turn is over.
        store.insert_task(&open_task("task_b", None)).unwrap();
        store.claim_task("task_b", author, None).unwrap();
        expire_claim(&store, "task_b");
        store.release_expired_claims().unwrap();
        store
            .claim_task("task_b", "agent://demo/opus", None)
            .unwrap();
        assert!(!store.complete_released_task("task_b", author).unwrap());
        assert_eq!(store.get_task("task_b").unwrap().unwrap().status, "claimed");
    }

    #[test]
    fn test_huge_lease_is_capped_without_panic() {
        let store = Store::new_in_memory().unwrap();
        store.insert_task(&open_task("task_huge", None)).unwrap();
        let before = Utc::now();
        let outcome = store
            .claim_task("task_huge", "agent://x/y", Some(u64::MAX))
            .unwrap();
        let ClaimOutcome::Claimed { lease_expires_at } = outcome else {
            panic!("expected a claim, got {outcome:?}");
        };
        let expires = chrono::DateTime::parse_from_rfc3339(&lease_expires_at)
            .unwrap()
            .with_timezone(&Utc);
        let max = chrono::Duration::seconds(MAX_LEASE_SECONDS as i64);
        assert!(expires <= Utc::now() + max + chrono::Duration::seconds(1));
        assert!(expires >= before + max - chrono::Duration::seconds(1));

        let task = store.get_task("task_huge").unwrap().unwrap();
        assert_eq!(task.lease_seconds, Some(MAX_LEASE_SECONDS));
        // Heartbeat renewal works with the capped lease.
        assert!(store.renew_claim("task_huge", "agent://x/y").unwrap());

        // A huge lease supplied at creation time is capped too.
        store
            .insert_task(&open_task("task_huge2", Some(u64::MAX)))
            .unwrap();
        assert_eq!(
            store.get_task("task_huge2").unwrap().unwrap().lease_seconds,
            Some(MAX_LEASE_SECONDS)
        );
        let i64_max_plus = (i64::MAX as u64) + 1;
        assert!(matches!(
            store
                .claim_task("task_huge2", "agent://x/y", Some(i64_max_plus))
                .unwrap(),
            ClaimOutcome::Claimed { .. }
        ));
    }

    #[test]
    fn test_board_fields_round_trip_and_lifecycle_timestamps() {
        let store = Store::new_in_memory().unwrap();
        let mut task = open_task("task_board", None);
        task.depends_on = vec!["task_a".into(), "task_b".into()];
        task.team = Some("home".into());
        task.created_at = Some("2026-01-01T10:00:00Z".into());
        store.insert_task(&task).unwrap();
        let got = store.get_task("task_board").unwrap().unwrap();
        assert_eq!(got.depends_on, task.depends_on);
        assert_eq!(got.team.as_deref(), Some("home"));
        assert_eq!(got.created_at, task.created_at);
        assert!(got.claimed_at.is_none());

        // Claim stamps claimed_at; a re-claim by the holder keeps it and
        // keeps in_progress.
        store.claim_task("task_board", "agent://x/y", None).unwrap();
        let claimed = store.get_task("task_board").unwrap().unwrap();
        assert!(claimed.claimed_at.is_some());
        let mut started = claimed.clone();
        started.status = "in_progress".into();
        started.started_at = Some("2026-01-01T10:05:00Z".into());
        assert!(store.update_task_if_status(&started, "claimed").unwrap());
        // A stale expected status is refused.
        assert!(!store.update_task_if_status(&started, "claimed").unwrap());
        store.claim_task("task_board", "agent://x/y", None).unwrap();
        let again = store.get_task("task_board").unwrap().unwrap();
        assert_eq!(again.status, "in_progress");
        assert_eq!(again.claimed_at, claimed.claimed_at);
        assert_eq!(again.started_at.as_deref(), Some("2026-01-01T10:05:00Z"));

        // Blocked tasks cannot be claimed; blocked_from is persisted.
        let mut blocked = again.clone();
        blocked.status = "blocked".into();
        blocked.blocked_from = Some("in_progress".into());
        assert!(store
            .update_task_if_status(&blocked, "in_progress")
            .unwrap());
        assert_eq!(
            store
                .get_task("task_board")
                .unwrap()
                .unwrap()
                .blocked_from
                .as_deref(),
            Some("in_progress")
        );
        assert!(matches!(
            store.claim_task("task_board", "agent://x/y", None).unwrap(),
            ClaimOutcome::NotClaimable { .. }
        ));

        assert!(store.complete_task("task_board").unwrap());
        assert!(store
            .get_task("task_board")
            .unwrap()
            .unwrap()
            .completed_at
            .is_some());
    }
}
