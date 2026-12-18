use crate::Store;
use chrono::Utc;
use mellowmesh_core::decision::Decision;
use rusqlite::params;

const DECISION_COLUMNS: &str = "id, title, question, created_by, required_decider, status, options, response_option_id, response_timestamp, responded_by";

fn decision_from_row(row: &rusqlite::Row) -> rusqlite::Result<Decision> {
    let options_str: String = row.get(6)?;
    let ts_str: Option<String> = row.get(8)?;
    let response_timestamp = ts_str.and_then(|s| {
        chrono::DateTime::parse_from_rfc3339(&s)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .ok()
    });

    Ok(Decision {
        id: row.get(0)?,
        title: row.get(1)?,
        question: row.get(2)?,
        created_by: row.get(3)?,
        required_decider: row.get(4)?,
        status: row.get(5)?,
        options: serde_json::from_str(&options_str).unwrap_or_default(),
        response_option_id: row.get(7)?,
        response_timestamp,
        responded_by: row.get(9)?,
    })
}

impl Store {
    pub fn insert_decision(&self, dec: &Decision) -> anyhow::Result<()> {
        let conn = self.conn()?;
        let options_json = serde_json::to_string(&dec.options)?;
        let ts_str = dec.response_timestamp.map(|t| t.to_rfc3339());

        conn.execute(
            "INSERT INTO decisions (id, title, question, created_by, required_decider, status, options, response_option_id, response_timestamp, responded_by)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                dec.id,
                dec.title,
                dec.question,
                dec.created_by,
                dec.required_decider,
                dec.status,
                options_json,
                dec.response_option_id,
                ts_str,
                dec.responded_by
            ],
        )?;
        Ok(())
    }

    /// Insert `dec` unless an open decision already asks its decider the same
    /// thing (see [`Decision::asks_same_as`]). Returns that open decision
    /// when there is one, and `None` when `dec` was inserted. The check and
    /// the insert run in one write transaction, so agents filing the same
    /// request at once still get a single decision.
    pub fn insert_decision_unless_asked(&self, dec: &Decision) -> anyhow::Result<Option<Decision>> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let existing = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {DECISION_COLUMNS} FROM decisions
                 WHERE required_decider = ?1 AND status IN ('requested', 'discussed')
                 ORDER BY rowid"
            ))?;
            let rows = stmt.query_map(params![dec.required_decider], decision_from_row)?;
            let mut found = None;
            for row in rows {
                let open = row?;
                if open.asks_same_as(dec) {
                    found = Some(open);
                    break;
                }
            }
            found
        };
        if existing.is_none() {
            tx.execute(
                "INSERT INTO decisions (id, title, question, created_by, required_decider, status, options, response_option_id, response_timestamp, responded_by)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    dec.id,
                    dec.title,
                    dec.question,
                    dec.created_by,
                    dec.required_decider,
                    dec.status,
                    serde_json::to_string(&dec.options)?,
                    dec.response_option_id,
                    dec.response_timestamp.map(|t| t.to_rfc3339()),
                    dec.responded_by
                ],
            )?;
        }
        tx.commit()?;
        Ok(existing)
    }

    /// Mark an unanswered decision withdrawn by its proposer. Returns `true`
    /// if this call withdrew it; an answered or already withdrawn decision
    /// is left as it is.
    pub fn withdraw_decision(&self, id: &str, withdrawn_by: &str) -> anyhow::Result<bool> {
        let conn = self.conn()?;
        let updated = conn.execute(
            "UPDATE decisions SET status = ?2, response_timestamp = ?3, responded_by = ?4
             WHERE id = ?1 AND status IN ('requested', 'discussed')",
            params![
                id,
                mellowmesh_core::decision::WITHDRAWN,
                Utc::now().to_rfc3339(),
                withdrawn_by
            ],
        )?;
        Ok(updated > 0)
    }

    pub fn get_decision(&self, id: &str) -> anyhow::Result<Option<Decision>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {DECISION_COLUMNS} FROM decisions WHERE id = ?1"
        ))?;
        let mut rows = stmt.query(params![id])?;

        if let Some(row) = rows.next()? {
            Ok(Some(decision_from_row(row)?))
        } else {
            Ok(None)
        }
    }

    pub fn list_decisions(&self) -> anyhow::Result<Vec<Decision>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(&format!("SELECT {DECISION_COLUMNS} FROM decisions"))?;
        let rows = stmt.query_map([], decision_from_row)?;

        let mut decisions = Vec::new();
        for r in rows {
            decisions.push(r?);
        }
        Ok(decisions)
    }

    /// Record a decision response, including the resolved `status`
    /// (`"approved"` / `"rejected"` / `"answered"`) and which principal
    /// answered it. The update only applies while the decision is still
    /// awaiting an answer, so a decision can be answered exactly once and a
    /// human's rejection can never be silently overwritten by a later call.
    /// Returns `true` if this call recorded the answer.
    pub fn respond_decision(
        &self,
        id: &str,
        option_id: &str,
        status: &str,
        responded_by: Option<&str>,
    ) -> anyhow::Result<bool> {
        let conn = self.conn()?;
        let now = Utc::now().to_rfc3339();
        let updated = conn.execute(
            "UPDATE decisions
             SET response_option_id = ?2, response_timestamp = ?3, status = ?4, responded_by = ?5
             WHERE id = ?1 AND status NOT IN ('approved', 'rejected', 'answered', 'withdrawn')",
            params![id, option_id, now, status, responded_by],
        )?;
        Ok(updated > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: &str, by: &str, title: &str) -> Decision {
        Decision {
            id: id.into(),
            title: title.into(),
            question: "Ship it?".into(),
            created_by: by.into(),
            required_decider: "human://demo".into(),
            status: "requested".into(),
            options: vec![],
            response_option_id: None,
            response_timestamp: None,
            responded_by: None,
        }
    }

    #[test]
    fn the_same_open_question_is_asked_once() {
        let store = Store::new_in_memory().unwrap();
        let first = ask("d1", "agent://demo/haiku", "Publish the launch kit?");
        assert_eq!(store.insert_decision_unless_asked(&first).unwrap(), None);

        // Another agent files the same request: it gets the first one back.
        let again = ask("d2", "agent://demo/sonnet", "publish the launch kit");
        let existing = store.insert_decision_unless_asked(&again).unwrap();
        assert_eq!(existing.map(|d| d.id), Some("d1".to_string()));
        assert!(store.get_decision("d2").unwrap().is_none());

        // A different question is a new decision.
        let other = ask("d3", "agent://demo/sonnet", "Publish the German kit?");
        assert_eq!(store.insert_decision_unless_asked(&other).unwrap(), None);

        // Once the first is answered, the question may be asked again.
        assert!(store
            .respond_decision("d1", "approve", "approved", Some("human://demo"))
            .unwrap());
        assert_eq!(store.insert_decision_unless_asked(&again).unwrap(), None);
    }

    #[test]
    fn a_withdrawn_decision_cannot_be_answered() {
        let store = Store::new_in_memory().unwrap();
        store
            .insert_decision(&ask("d1", "agent://demo/chatgpt", "Approve the kit"))
            .unwrap();
        assert!(store
            .withdraw_decision("d1", "agent://demo/chatgpt")
            .unwrap());
        assert!(!store
            .withdraw_decision("d1", "agent://demo/chatgpt")
            .unwrap());
        let d = store.get_decision("d1").unwrap().unwrap();
        assert_eq!(d.status, "withdrawn");
        assert_eq!(d.responded_by.as_deref(), Some("agent://demo/chatgpt"));
        assert!(!store
            .respond_decision("d1", "approve", "approved", Some("human://demo"))
            .unwrap());

        // An answered decision cannot be withdrawn.
        store
            .insert_decision(&ask("d2", "agent://demo/chatgpt", "Other"))
            .unwrap();
        assert!(store
            .respond_decision("d2", "approve", "approved", Some("human://demo"))
            .unwrap());
        assert!(!store
            .withdraw_decision("d2", "agent://demo/chatgpt")
            .unwrap());
    }
}
