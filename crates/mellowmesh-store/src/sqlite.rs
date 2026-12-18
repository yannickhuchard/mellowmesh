use directories::ProjectDirs;
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::params;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Store {
    pool: Pool<SqliteConnectionManager>,
}

impl Store {
    pub fn new<P: AsRef<Path>>(path: P) -> anyhow::Result<Self> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let manager = SqliteConnectionManager::file(path_ref).with_init(|c| {
            c.pragma_update(None, "busy_timeout", 5000)?;
            c.pragma_update(None, "journal_mode", "WAL")?;
            c.pragma_update(None, "synchronous", "NORMAL")?;
            Ok(())
        });
        let pool = Pool::new(manager)?;
        let store = Store { pool };
        store.run_migrations()?;
        Ok(store)
    }

    pub fn new_in_memory() -> anyhow::Result<Self> {
        // A bare `:memory:` database is private to a single connection, so a
        // multi-connection pool would yield several independent, unmigrated
        // schemas (and a shared-cache in-memory DB raises `SQLITE_LOCKED`
        // under concurrent access, which `busy_timeout` does not retry).
        // Pinning the pool to a single connection gives every caller the same
        // migrated database and serializes access cleanly — correct for the
        // tests and tools that use in-memory stores. Production uses the
        // file-backed, WAL, multi-connection [`Store::new`].
        let manager = SqliteConnectionManager::memory().with_init(|c| {
            c.pragma_update(None, "busy_timeout", 5000)?;
            Ok(())
        });
        let pool = Pool::builder().max_size(1).build(manager)?;
        let store = Store { pool };
        store.run_migrations()?;
        Ok(store)
    }

    pub fn conn(&self) -> Result<r2d2::PooledConnection<SqliteConnectionManager>, r2d2::Error> {
        self.pool.get()
    }

    fn run_migrations(&self) -> anyhow::Result<()> {
        let conn = self.conn()?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                topic TEXT NOT NULL,
                from_identity TEXT NOT NULL,
                owner_identity TEXT,
                timestamp TEXT NOT NULL,
                content_type TEXT NOT NULL,
                body TEXT NOT NULL,
                headers TEXT,
                payload TEXT
            )",
            [],
        )?;

        // Add persistence_mode column to messages table if not exists
        let _ = conn.execute(
            "ALTER TABLE messages ADD COLUMN persistence_mode TEXT DEFAULT 'queryable'",
            [],
        );

        conn.execute(
            "CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(id, topic, body)",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS topic_summaries (
                topic TEXT PRIMARY KEY,
                summary TEXT NOT NULL,
                generated_at TEXT NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS trace_sessions (
                id TEXT PRIMARY KEY,
                target_type TEXT NOT NULL,
                target TEXT NOT NULL,
                level TEXT NOT NULL,
                enabled_by TEXT NOT NULL,
                reason TEXT,
                started_at TEXT NOT NULL,
                expires_at TEXT NOT NULL,
                persistence_mode TEXT NOT NULL,
                retention TEXT NOT NULL,
                max_messages_per_second INTEGER,
                max_bytes_per_second INTEGER,
                topics TEXT NOT NULL,
                status TEXT NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS agents (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                owner TEXT NOT NULL,
                mode TEXT NOT NULL,
                capabilities TEXT NOT NULL,
                status TEXT NOT NULL,
                last_seen TEXT NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS agent_profiles (
                agent_id TEXT PRIMARY KEY,
                profile TEXT NOT NULL,
                rev INTEGER NOT NULL,
                last_sync TEXT,
                delivered_rev INTEGER NOT NULL DEFAULT 0,
                first_rev INTEGER NOT NULL DEFAULT 0,
                acked_at TEXT,
                presence TEXT NOT NULL DEFAULT '',
                home INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS tasks (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                description TEXT,
                created_from TEXT,
                created_by TEXT NOT NULL,
                status TEXT NOT NULL,
                priority TEXT NOT NULL,
                topics TEXT NOT NULL,
                required_capabilities TEXT NOT NULL,
                assigned_to TEXT,
                claimed_by TEXT,
                deadline TEXT,
                artifacts TEXT NOT NULL,
                decisions TEXT NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS decisions (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                question TEXT NOT NULL,
                created_by TEXT NOT NULL,
                required_decider TEXT NOT NULL,
                status TEXT NOT NULL,
                options TEXT NOT NULL,
                response_option_id TEXT,
                response_timestamp TEXT
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS identity_mappings (
                external_id TEXT PRIMARY KEY,
                mellowmesh_id TEXT NOT NULL
            )",
            [],
        )?;

        // Wiki Tables
        conn.execute(
            "CREATE TABLE IF NOT EXISTS wiki_pages (
                wiki TEXT NOT NULL,
                path TEXT NOT NULL,
                doc_type TEXT NOT NULL,
                title TEXT NOT NULL,
                description TEXT,
                tags TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                resource TEXT,
                body TEXT NOT NULL,
                PRIMARY KEY (wiki, path)
            )",
            [],
        )?;

        conn.execute(
            "CREATE VIRTUAL TABLE IF NOT EXISTS wiki_pages_fts USING fts5(
                wiki,
                path,
                title,
                description,
                body
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS wiki_links (
                wiki TEXT NOT NULL,
                source_path TEXT NOT NULL,
                target_path TEXT NOT NULL,
                PRIMARY KEY (wiki, source_path, target_path),
                FOREIGN KEY (wiki, source_path) REFERENCES wiki_pages(wiki, path) ON DELETE CASCADE
            )",
            [],
        )?;

        // Migrations for parent_id in messages and tasks
        let _ = conn.execute("ALTER TABLE messages ADD COLUMN parent_id TEXT", []);
        let _ = conn.execute("ALTER TABLE tasks ADD COLUMN parent_id TEXT", []);

        // Migrations for claim leases on tasks
        let _ = conn.execute("ALTER TABLE tasks ADD COLUMN lease_seconds INTEGER", []);
        let _ = conn.execute("ALTER TABLE tasks ADD COLUMN claim_expires_at TEXT", []);

        // Task boards: dependencies, team, hub-set lifecycle timestamps.
        for column in [
            "depends_on TEXT NOT NULL DEFAULT '[]'",
            "team TEXT",
            "created_at TEXT",
            "claimed_at TEXT",
            "started_at TEXT",
            "completed_at TEXT",
            "blocked_from TEXT",
            // The holder whose lease lapsed, until someone claims the task.
            "released_from TEXT",
        ] {
            let _ = conn.execute(&format!("ALTER TABLE tasks ADD COLUMN {column}"), []);
        }

        // Network access control: network setting, spaces, teams.
        crate::network_store::migrate(&conn)?;

        // Auth: principals, bearer tokens, and decision audit trail
        conn.execute(
            "CREATE TABLE IF NOT EXISTS principals (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                display_name TEXT,
                created_at TEXT NOT NULL
            )",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS tokens (
                id TEXT PRIMARY KEY,
                principal TEXT NOT NULL,
                token_hash TEXT NOT NULL UNIQUE,
                read_scopes TEXT NOT NULL,
                write_scopes TEXT NOT NULL,
                created_at TEXT NOT NULL,
                revoked INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS app_config (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )",
            [],
        )?;
        let _ = conn.execute("ALTER TABLE decisions ADD COLUMN responded_by TEXT", []);
        // Link a token to its derived e2e key id so revocation can delete the
        // key too, instead of leaving orphaned key material behind.
        let _ = conn.execute("ALTER TABLE tokens ADD COLUMN e2e_key_id TEXT", []);
        // Optional token label (e.g. the name of a paired device).
        let _ = conn.execute("ALTER TABLE tokens ADD COLUMN label TEXT", []);
        // Device tokens (minted by `POST /pair`): a pending one expires at
        // `expires_at` (unix seconds) unless used first; first use and last
        // use are recorded (unix seconds).
        for column in [
            "device INTEGER NOT NULL DEFAULT 0",
            "expires_at INTEGER",
            "first_used_at INTEGER",
            "last_seen_at INTEGER",
        ] {
            let _ = conn.execute(&format!("ALTER TABLE tokens ADD COLUMN {column}"), []);
        }

        // End-to-end encryption keys, keyed by the token's derived key id.
        // Stored so the daemon can decrypt relayed envelopes without ever
        // holding the plaintext token or transmitting the key over the wire.
        conn.execute(
            "CREATE TABLE IF NOT EXISTS e2e_keys (
                key_id TEXT PRIMARY KEY,
                e2e_key TEXT NOT NULL
            )",
            [],
        )?;

        // Table for Topic Schema Contracts
        conn.execute(
            "CREATE TABLE IF NOT EXISTS topic_schemas (
                topic_pattern TEXT NOT NULL,
                version TEXT NOT NULL,
                schema_content TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL,
                PRIMARY KEY (topic_pattern, version)
            )",
            [],
        )?;

        // Table for Named Topics
        conn.execute(
            "CREATE TABLE IF NOT EXISTS named_topics (
                name TEXT PRIMARY KEY,
                topic TEXT NOT NULL
            )",
            [],
        )?;

        // Indexes for the hot query paths (history, topic-prefix filters,
        // lease sweeps, wiki backlinks).
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_messages_timestamp ON messages(timestamp);
             CREATE INDEX IF NOT EXISTS idx_messages_topic_timestamp ON messages(topic, timestamp);
             CREATE INDEX IF NOT EXISTS idx_tasks_status_claim_expires ON tasks(status, claim_expires_at);
             CREATE INDEX IF NOT EXISTS idx_wiki_links_target ON wiki_links(wiki, target_path);",
        )?;

        // One-off migrations, each recorded by name once applied.
        conn.execute(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                name TEXT PRIMARY KEY,
                applied_at TEXT NOT NULL
            )",
            [],
        )?;
        self.run_once(&conn, "messages_fts_rowid_v1", |tx| {
            // Rebuild the message FTS index from the messages table so each
            // indexed message has exactly one FTS row whose rowid equals the
            // message's rowid (older versions could index an id repeatedly
            // or index content that differs from the stored message).
            tx.execute_batch(
                "DELETE FROM messages_fts;
                 INSERT INTO messages_fts (rowid, id, topic, body)
                     SELECT rowid, id, topic, body FROM messages
                     WHERE persistence_mode = 'queryable';",
            )?;
            Ok(())
        })?;

        Ok(())
    }

    /// Runs `f` in a transaction unless a migration called `name` has
    /// already been recorded, then records it.
    fn run_once(
        &self,
        conn: &rusqlite::Connection,
        name: &str,
        f: impl FnOnce(&rusqlite::Transaction) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let tx =
            rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        let applied: bool = tx
            .prepare("SELECT 1 FROM schema_migrations WHERE name = ?1")?
            .exists(params![name])?;
        if !applied {
            f(&tx)?;
            tx.execute(
                "INSERT INTO schema_migrations (name, applied_at) VALUES (?1, ?2)",
                params![name, chrono::Utc::now().to_rfc3339()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // Schema Management Implementations
    pub fn insert_schema(
        &self,
        schema: &mellowmesh_core::persistence::TopicSchema,
    ) -> anyhow::Result<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO topic_schemas (topic_pattern, version, schema_content, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(topic_pattern, version) DO UPDATE SET
                schema_content = excluded.schema_content,
                status = excluded.status,
                created_at = excluded.created_at",
            params![
                schema.topic_pattern,
                schema.version,
                schema.schema_content,
                schema.status,
                schema.created_at.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn get_schema(
        &self,
        topic_pattern: &str,
        version: &str,
    ) -> anyhow::Result<Option<mellowmesh_core::persistence::TopicSchema>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT topic_pattern, version, schema_content, status, created_at 
             FROM topic_schemas 
             WHERE topic_pattern = ?1 AND version = ?2",
        )?;
        let mut rows = stmt.query(params![topic_pattern, version])?;
        if let Some(row) = rows.next()? {
            let created_at_str: String = row.get(4)?;
            let created_at =
                chrono::DateTime::parse_from_rfc3339(&created_at_str)?.with_timezone(&chrono::Utc);
            Ok(Some(mellowmesh_core::persistence::TopicSchema {
                topic_pattern: row.get(0)?,
                version: row.get(1)?,
                schema_content: row.get(2)?,
                status: row.get(3)?,
                created_at,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn list_schemas(&self) -> anyhow::Result<Vec<mellowmesh_core::persistence::TopicSchema>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT topic_pattern, version, schema_content, status, created_at 
             FROM topic_schemas 
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let created_at_str: String = row.get(4)?;
            let created_at = chrono::DateTime::parse_from_rfc3339(&created_at_str)
                .map(|dt| dt.with_timezone(&chrono::Utc))
                .map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        4,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;
            Ok(mellowmesh_core::persistence::TopicSchema {
                topic_pattern: row.get(0)?,
                version: row.get(1)?,
                schema_content: row.get(2)?,
                status: row.get(3)?,
                created_at,
            })
        })?;
        let mut schemas = Vec::new();
        for r in rows {
            schemas.push(r?);
        }
        Ok(schemas)
    }

    pub fn remove_schema(&self, topic_pattern: &str, version: &str) -> anyhow::Result<()> {
        let conn = self.conn()?;
        conn.execute(
            "DELETE FROM topic_schemas WHERE topic_pattern = ?1 AND version = ?2",
            params![topic_pattern, version],
        )?;
        Ok(())
    }

    pub fn set_schema_status(
        &self,
        topic_pattern: &str,
        version: &str,
        status: &str,
    ) -> anyhow::Result<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE topic_schemas SET status = ?3 WHERE topic_pattern = ?1 AND version = ?2",
            params![topic_pattern, version, status],
        )?;
        Ok(())
    }

    pub fn get_schemas_for_topic(
        &self,
        topic: &str,
    ) -> anyhow::Result<Vec<mellowmesh_core::persistence::TopicSchema>> {
        let schemas = self.list_schemas()?;
        let matched = schemas
            .into_iter()
            .filter(|s| {
                s.status == "active" && mellowmesh_core::topic::match_topic(&s.topic_pattern, topic)
            })
            .collect();
        Ok(matched)
    }
}

pub fn default_db_path() -> PathBuf {
    if let Ok(path) = std::env::var("MELLOWMESH_DB") {
        return PathBuf::from(path);
    }
    if let Some(proj_dirs) = ProjectDirs::from("com", "mellowmesh", "mellowmesh") {
        let data_dir = proj_dirs.data_dir();
        return data_dir.join("mellowmesh.db");
    }
    PathBuf::from("mellowmesh.db")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use mellowmesh_core::agent::AgentRegistration;
    use mellowmesh_core::decision::{Decision, DecisionOption};
    use mellowmesh_core::message::Message;
    use mellowmesh_core::task::Task;

    #[test]
    fn test_store_init() {
        let store = Store::new_in_memory();
        assert!(store.is_ok());
        let store = store.unwrap();
        assert!(store.conn().is_ok());
    }

    #[test]
    fn test_message_store() {
        let store = Store::new_in_memory().unwrap();
        let msg = Message {
            id: "msg_1".to_string(),
            topic: "test.topic".to_string(),
            from: "human://yannick".to_string(),
            owner: Some("human://yannick".to_string()),
            timestamp: Utc::now(),
            content_type: "text/plain".to_string(),
            body: "Hello MellowMesh".to_string(),
            headers: None,
            payload: None,
            parent_id: None,
        };

        store.insert_message(&msg).unwrap();

        let retrieved = store.get_message("msg_1").unwrap().unwrap();
        assert_eq!(retrieved.body, "Hello MellowMesh");
        assert_eq!(retrieved.topic, "test.topic");

        let history = store.get_history(10).unwrap();
        assert_eq!(history.len(), 1);

        let search = store.search_messages("MellowMesh").unwrap();
        assert_eq!(search.len(), 1);

        let topics = store.list_topics().unwrap();
        assert_eq!(topics, vec!["test.topic".to_string()]);
    }

    #[test]
    fn test_agent_store() {
        let store = Store::new_in_memory().unwrap();
        let agent = AgentRegistration {
            id: "agent://codex".to_string(),
            name: "codex".to_string(),
            owner: "human://yannick".to_string(),
            mode: "human-piloted".to_string(),
            capabilities: vec!["code.write".to_string()],
        };

        store.register_agent(&agent).unwrap();

        let retrieved = store.get_agent("agent://codex").unwrap().unwrap();
        assert_eq!(retrieved.name, "codex");
        assert_eq!(retrieved.capabilities, vec!["code.write".to_string()]);

        let list = store.list_agents().unwrap();
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn test_task_store() {
        let store = Store::new_in_memory().unwrap();
        let task = Task {
            id: "task_1".to_string(),
            title: "Test Task".to_string(),
            description: Some("Description".to_string()),
            created_from: None,
            created_by: "human://yannick".to_string(),
            status: "open".to_string(),
            priority: "high".to_string(),
            topics: vec!["_project.test".to_string()],
            required_capabilities: vec!["code.write".to_string()],
            assigned_to: None,
            claimed_by: None,
            deadline: None,
            artifacts: vec![],
            decisions: vec![],
            parent_id: None,
            lease_seconds: None,
            claim_expires_at: None,
            ..Default::default()
        };

        store.insert_task(&task).unwrap();

        let retrieved = store.get_task("task_1").unwrap().unwrap();
        assert_eq!(retrieved.title, "Test Task");
        assert_eq!(retrieved.status, "open");

        let outcome = store.claim_task("task_1", "agent://codex", None).unwrap();
        assert!(matches!(
            outcome,
            crate::task_store::ClaimOutcome::Claimed { .. }
        ));
        let claimed = store.get_task("task_1").unwrap().unwrap();
        assert_eq!(claimed.status, "claimed");
        assert_eq!(claimed.claimed_by, Some("agent://codex".to_string()));
        assert!(claimed.claim_expires_at.is_some());

        store.complete_task("task_1").unwrap();
        let completed = store.get_task("task_1").unwrap().unwrap();
        assert_eq!(completed.status, "completed");
        assert_eq!(completed.claim_expires_at, None);
    }

    fn make_open_task(id: &str) -> Task {
        Task {
            id: id.to_string(),
            title: format!("Task {id}"),
            description: None,
            created_from: None,
            created_by: "human://yannick".to_string(),
            status: "open".to_string(),
            priority: "medium".to_string(),
            topics: vec!["_project.test".to_string()],
            required_capabilities: vec![],
            assigned_to: None,
            claimed_by: None,
            deadline: None,
            artifacts: vec![],
            decisions: vec![],
            parent_id: None,
            lease_seconds: None,
            claim_expires_at: None,
            ..Default::default()
        }
    }

    #[test]
    fn test_claim_conflict_and_reclaim_by_same_agent() {
        use crate::task_store::ClaimOutcome;
        let store = Store::new_in_memory().unwrap();
        store.insert_task(&make_open_task("task_lease")).unwrap();

        // First claim succeeds
        let outcome = store
            .claim_task("task_lease", "agent://yannick/coder", Some(300))
            .unwrap();
        assert!(matches!(outcome, ClaimOutcome::Claimed { .. }));

        // A second agent claiming while the lease is live is a conflict
        let outcome = store
            .claim_task("task_lease", "agent://yannick/tester", Some(300))
            .unwrap();
        assert_eq!(
            outcome,
            ClaimOutcome::Conflict {
                held_by: "agent://yannick/coder".to_string()
            }
        );

        // The holder re-claiming renews rather than conflicts
        let outcome = store
            .claim_task("task_lease", "agent://yannick/coder", Some(300))
            .unwrap();
        assert!(matches!(outcome, ClaimOutcome::Claimed { .. }));

        // Claiming a nonexistent task reports NotFound
        let outcome = store
            .claim_task("task_ghost", "agent://yannick/coder", None)
            .unwrap();
        assert_eq!(outcome, ClaimOutcome::NotFound);

        // Completed tasks are not claimable
        store.complete_task("task_lease").unwrap();
        let outcome = store
            .claim_task("task_lease", "agent://yannick/tester", None)
            .unwrap();
        assert_eq!(
            outcome,
            ClaimOutcome::NotClaimable {
                status: "completed".to_string()
            }
        );
    }

    #[test]
    fn test_expired_lease_release_and_takeover() {
        use crate::task_store::ClaimOutcome;
        let store = Store::new_in_memory().unwrap();
        store.insert_task(&make_open_task("task_exp")).unwrap();

        // Claim, then force the lease into the past
        store
            .claim_task("task_exp", "agent://yannick/crashed", Some(60))
            .unwrap();
        store
            .conn()
            .unwrap()
            .execute(
                "UPDATE tasks SET claim_expires_at = '2000-01-01T00:00:00Z' WHERE id = 'task_exp'",
                [],
            )
            .unwrap();

        // Another agent can take over an expired claim directly
        let outcome = store
            .claim_task("task_exp", "agent://yannick/rescuer", Some(60))
            .unwrap();
        assert!(matches!(outcome, ClaimOutcome::Claimed { .. }));
        let task = store.get_task("task_exp").unwrap().unwrap();
        assert_eq!(task.claimed_by, Some("agent://yannick/rescuer".to_string()));

        // Expire again and verify the sweeper path releases it to open
        store
            .conn()
            .unwrap()
            .execute(
                "UPDATE tasks SET claim_expires_at = '2000-01-01T00:00:00Z' WHERE id = 'task_exp'",
                [],
            )
            .unwrap();
        let released = store.release_expired_claims().unwrap();
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].id, "task_exp");
        let task = store.get_task("task_exp").unwrap().unwrap();
        assert_eq!(task.status, "open");
        assert_eq!(task.claimed_by, None);
        assert_eq!(task.claim_expires_at, None);
    }

    #[test]
    fn test_renew_claim() {
        let store = Store::new_in_memory().unwrap();
        store.insert_task(&make_open_task("task_renew")).unwrap();
        store
            .claim_task("task_renew", "agent://yannick/coder", Some(600))
            .unwrap();
        let before = store
            .get_task("task_renew")
            .unwrap()
            .unwrap()
            .claim_expires_at
            .unwrap();

        // Renewal by the holder succeeds; by a stranger it does not
        assert!(store
            .renew_claim("task_renew", "agent://yannick/coder")
            .unwrap());
        assert!(!store
            .renew_claim("task_renew", "agent://yannick/impostor")
            .unwrap());

        let after = store
            .get_task("task_renew")
            .unwrap()
            .unwrap()
            .claim_expires_at
            .unwrap();
        assert!(after >= before);
    }

    #[test]
    fn test_delete_messages_before() {
        let store = Store::new_in_memory().unwrap();
        let mut old_msg = Message {
            id: "msg_old".to_string(),
            topic: "_forum.general".to_string(),
            from: "human://yannick".to_string(),
            owner: None,
            timestamp: Utc::now() - chrono::Duration::days(365),
            content_type: "text/plain".to_string(),
            body: "ancient history".to_string(),
            headers: None,
            payload: None,
            parent_id: None,
        };
        store.insert_message(&old_msg).unwrap();
        old_msg.id = "msg_new".to_string();
        old_msg.timestamp = Utc::now();
        old_msg.body = "fresh news".to_string();
        store.insert_message(&old_msg).unwrap();

        let cutoff = (Utc::now() - chrono::Duration::days(30)).to_rfc3339();
        let deleted = store
            .delete_messages_before("_forum.general", &cutoff)
            .unwrap();
        assert_eq!(deleted, 1);
        assert!(store.get_message("msg_old").unwrap().is_none());
        assert!(store.get_message("msg_new").unwrap().is_some());
    }

    #[test]
    fn test_decision_store() {
        let store = Store::new_in_memory().unwrap();
        let dec = Decision {
            id: "decision_1".to_string(),
            title: "Test Decision".to_string(),
            question: "Question?".to_string(),
            created_by: "agent://codex".to_string(),
            required_decider: "human://yannick".to_string(),
            status: "requested".to_string(),
            options: vec![
                DecisionOption {
                    id: "option_1".to_string(),
                    label: "Yes".to_string(),
                    pros: vec![],
                    cons: vec![],
                    outcome: Some(mellowmesh_core::decision::DecisionOutcome::Approve),
                },
                DecisionOption {
                    id: "option_2".to_string(),
                    label: "No".to_string(),
                    pros: vec![],
                    cons: vec![],
                    outcome: Some(mellowmesh_core::decision::DecisionOutcome::Reject),
                },
            ],
            response_option_id: None,
            response_timestamp: None,
            responded_by: None,
        };

        store.insert_decision(&dec).unwrap();

        let retrieved = store.get_decision("decision_1").unwrap().unwrap();
        assert_eq!(retrieved.title, "Test Decision");

        let did = store
            .respond_decision(
                "decision_1",
                "option_1",
                "approved",
                Some("human://yannick"),
            )
            .unwrap();
        assert!(did);
        let responded = store.get_decision("decision_1").unwrap().unwrap();
        assert_eq!(responded.status, "approved");
        assert_eq!(responded.response_option_id, Some("option_1".to_string()));
        assert!(responded.response_timestamp.is_some());
        assert_eq!(responded.responded_by, Some("human://yannick".to_string()));

        // A decision is answered exactly once: a second response is refused,
        // so an approval can never be silently overwritten (and vice versa).
        let again = store
            .respond_decision("decision_1", "option_2", "rejected", Some("agent://codex"))
            .unwrap();
        assert!(!again, "already-answered decision must not be re-answered");
        let still = store.get_decision("decision_1").unwrap().unwrap();
        assert_eq!(still.status, "approved");
        assert_eq!(still.responded_by, Some("human://yannick".to_string()));
    }

    #[test]
    fn test_reject_is_recorded_as_rejected() {
        let store = Store::new_in_memory().unwrap();
        let dec = Decision {
            id: "decision_r".to_string(),
            title: "Deploy?".to_string(),
            question: "Ship to prod?".to_string(),
            created_by: "agent://codex".to_string(),
            required_decider: "human://yannick".to_string(),
            status: "requested".to_string(),
            options: vec![DecisionOption {
                id: "option_no".to_string(),
                label: "No".to_string(),
                pros: vec![],
                cons: vec![],
                outcome: Some(mellowmesh_core::decision::DecisionOutcome::Reject),
            }],
            response_option_id: None,
            response_timestamp: None,
            responded_by: None,
        };
        store.insert_decision(&dec).unwrap();
        let status = dec.status_for_option("option_no").unwrap();
        assert!(store
            .respond_decision("decision_r", "option_no", status, Some("human://yannick"))
            .unwrap());
        let responded = store.get_decision("decision_r").unwrap().unwrap();
        assert_eq!(
            responded.status, "rejected",
            "a human's rejection must persist as 'rejected', never 'approved'"
        );
    }

    #[test]
    fn test_identity_mappings() {
        let store = Store::new_in_memory().unwrap();
        store
            .insert_identity_mapping("discord://12345", "human://yannick")
            .unwrap();

        let retrieved = store.get_mellowmesh_id("discord://12345").unwrap();
        assert_eq!(retrieved, Some("human://yannick".to_string()));

        let not_found = store.get_mellowmesh_id("discord://unknown").unwrap();
        assert_eq!(not_found, None);

        let list = store.list_identity_mappings().unwrap();
        assert_eq!(
            list,
            vec![("discord://12345".to_string(), "human://yannick".to_string())]
        );

        // test upsert
        store
            .insert_identity_mapping("discord://12345", "human://admin")
            .unwrap();
        let retrieved_updated = store.get_mellowmesh_id("discord://12345").unwrap();
        assert_eq!(retrieved_updated, Some("human://admin".to_string()));
    }

    #[test]
    fn test_schema_store() {
        let store = Store::new_in_memory().unwrap();
        let schema = mellowmesh_core::persistence::TopicSchema {
            topic_pattern: "_artifact.invoice.**".to_string(),
            version: "v1".to_string(),
            schema_content: r#"{"type": "object"}"#.to_string(),
            status: "active".to_string(),
            created_at: Utc::now(),
        };

        // Insert
        store.insert_schema(&schema).unwrap();

        // Get
        let retrieved = store
            .get_schema("_artifact.invoice.**", "v1")
            .unwrap()
            .unwrap();
        assert_eq!(retrieved.topic_pattern, "_artifact.invoice.**");
        assert_eq!(retrieved.version, "v1");
        assert_eq!(retrieved.schema_content, r#"{"type": "object"}"#);
        assert_eq!(retrieved.status, "active");

        // List
        let list = store.list_schemas().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].topic_pattern, "_artifact.invoice.**");

        // Matching
        let matched = store
            .get_schemas_for_topic("_artifact.invoice.123")
            .unwrap();
        assert_eq!(matched.len(), 1);

        // Status change
        store
            .set_schema_status("_artifact.invoice.**", "v1", "paused")
            .unwrap();
        let updated = store
            .get_schema("_artifact.invoice.**", "v1")
            .unwrap()
            .unwrap();
        assert_eq!(updated.status, "paused");

        // Matching should be empty now because status is paused
        let matched_paused = store
            .get_schemas_for_topic("_artifact.invoice.123")
            .unwrap();
        assert!(matched_paused.is_empty());

        // Delete
        store.remove_schema("_artifact.invoice.**", "v1").unwrap();
        let deleted = store.get_schema("_artifact.invoice.**", "v1").unwrap();
        assert!(deleted.is_none());
    }

    #[test]
    fn test_parent_id_messages_tasks() {
        let store = Store::new_in_memory().unwrap();

        // Test message parent_id
        let msg = Message {
            id: "msg_2".to_string(),
            topic: "test.topic".to_string(),
            from: "human://yannick".to_string(),
            owner: Some("human://yannick".to_string()),
            timestamp: Utc::now(),
            content_type: "text/plain".to_string(),
            body: "Hello with parent".to_string(),
            headers: None,
            payload: None,
            parent_id: Some("msg_1".to_string()),
        };
        store.insert_message(&msg).unwrap();

        let retrieved_msg = store.get_message("msg_2").unwrap().unwrap();
        assert_eq!(retrieved_msg.parent_id, Some("msg_1".to_string()));

        // Test task parent_id
        let task = Task {
            id: "task_2".to_string(),
            title: "Test Task with parent".to_string(),
            description: Some("Description".to_string()),
            created_from: None,
            created_by: "human://yannick".to_string(),
            status: "open".to_string(),
            priority: "high".to_string(),
            topics: vec!["_project.test".to_string()],
            required_capabilities: vec!["code.write".to_string()],
            assigned_to: None,
            claimed_by: None,
            deadline: None,
            artifacts: vec![],
            decisions: vec![],
            parent_id: Some("task_1".to_string()),
            lease_seconds: None,
            claim_expires_at: None,
            ..Default::default()
        };
        store.insert_task(&task).unwrap();

        let retrieved_task = store.get_task("task_2").unwrap().unwrap();
        assert_eq!(retrieved_task.parent_id, Some("task_1".to_string()));
    }

    #[test]
    fn test_migrations_add_indexes_and_rebuild_message_fts() {
        let store = Store::new_in_memory().unwrap();
        {
            let conn = store.conn().unwrap();
            for idx in [
                "idx_messages_timestamp",
                "idx_messages_topic_timestamp",
                "idx_tasks_status_claim_expires",
                "idx_wiki_links_target",
            ] {
                let n: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                        params![idx],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(n, 1, "missing index {idx}");
            }

            // Simulate a database written by an older version: duplicate FTS
            // rows for one id and an FTS row whose content differs from the
            // stored message.
            conn.execute_batch(
                "INSERT INTO messages (id, topic, from_identity, timestamp, content_type, body, persistence_mode)
                     VALUES ('m_old', 't.a', 'a', '2026-01-01T00:00:00+00:00', 'text/plain', 'real body', 'queryable');
                 INSERT INTO messages (id, topic, from_identity, timestamp, content_type, body, persistence_mode)
                     VALUES ('m_ev', 't.a', 'a', '2026-01-01T00:00:00+00:00', 'text/plain', 'event body', 'event_log');
                 INSERT INTO messages_fts (id, topic, body) VALUES ('m_old', 't.a', 'real body');
                 INSERT INTO messages_fts (id, topic, body) VALUES ('m_old', 't.b', 'spoofed body');
                 DELETE FROM schema_migrations WHERE name = 'messages_fts_rowid_v1';",
            )
            .unwrap();
        }
        // Migrations are idempotent and re-run the recorded-once step.
        store.run_migrations().unwrap();
        store.run_migrations().unwrap();

        let conn = store.conn().unwrap();
        let rows: Vec<(i64, String, String)> = conn
            .prepare("SELECT rowid, id, body FROM messages_fts")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let msg_rowid: i64 = conn
            .query_row("SELECT rowid FROM messages WHERE id = 'm_old'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(
            rows,
            vec![(msg_rowid, "m_old".to_string(), "real body".to_string())]
        );
    }

    #[test]
    fn test_named_topic_store() {
        use mellowmesh_core::topic::NamedTopic;
        let store = Store::new_in_memory().unwrap();
        let topic = NamedTopic {
            name: "Mario Galaxy".to_string(),
            topic: "_forum.games.mario galaxy".to_string(),
        };

        store.register_named_topic(&topic).unwrap();

        let list = store.list_named_topics().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Mario Galaxy");
        assert_eq!(list[0].topic, "_forum.games.mario galaxy");

        // Test update
        let topic2 = NamedTopic {
            name: "Mario Galaxy".to_string(),
            topic: "_forum.games.mario galaxy.updated".to_string(),
        };
        store.register_named_topic(&topic2).unwrap();
        let list = store.list_named_topics().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].topic, "_forum.games.mario galaxy.updated");

        store.remove_named_topic("Mario Galaxy").unwrap();
        let list = store.list_named_topics().unwrap();
        assert!(list.is_empty());
    }
}
