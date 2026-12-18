use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// What selecting an option means for the action a decision proposes.
///
/// Absent (the default) means the option carries no approve/reject semantics,
/// so answering with it records the decision as `answered` rather than
/// `approved`. This is what keeps a human's *rejection* from being persisted
/// as an approval: a "Reject" option is marked [`DecisionOutcome::Reject`] and
/// resolves to the `rejected` status.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DecisionOutcome {
    Approve,
    Reject,
    Neutral,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DecisionOption {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub pros: Vec<String>,
    #[serde(default)]
    pub cons: Vec<String>,
    /// Approve/reject semantics of choosing this option. Optional for backward
    /// compatibility; `None` is treated as [`DecisionOutcome::Neutral`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<DecisionOutcome>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Decision {
    pub id: String, // e.g., "decision_01HZ..."
    pub title: String,
    pub question: String,
    pub created_by: String,       // e.g., "agent://architecture-reviewer"
    pub required_decider: String, // e.g., "human://yannick"
    pub status: String, // "requested", "discussed", "approved", "rejected", "deferred", etc.
    pub options: Vec<DecisionOption>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_option_id: Option<String>, // Chosen option ID
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_timestamp: Option<DateTime<Utc>>,
    /// Authenticated principal that answered the decision (audit trail).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub responded_by: Option<String>,
}

impl Decision {
    /// Resolve the terminal status a response should record for `option_id`,
    /// derived from that option's [`DecisionOutcome`]. Returns `None` when the
    /// id does not name an option of this decision, so callers reject invalid
    /// responses instead of recording a meaningless answer.
    pub fn status_for_option(&self, option_id: &str) -> Option<&'static str> {
        let option = self.options.iter().find(|o| o.id == option_id)?;
        Some(match option.outcome {
            Some(DecisionOutcome::Approve) => "approved",
            Some(DecisionOutcome::Reject) => "rejected",
            Some(DecisionOutcome::Neutral) | None => "answered",
        })
    }

    /// Whether the decision still awaits an answer.
    pub fn is_open(&self) -> bool {
        matches!(self.status.as_str(), "requested" | "discussed")
    }

    /// Whether `other` asks this decider the same thing: same decider and the
    /// same title once case, punctuation and spacing are ignored.
    pub fn asks_same_as(&self, other: &Decision) -> bool {
        self.required_decider == other.required_decider
            && title_key(&self.title) == title_key(&other.title)
    }
}

/// Status of a decision its proposer took back before anyone answered it.
pub const WITHDRAWN: &str = "withdrawn";

/// A title reduced to its lowercase words, so "Publish the kit?" and
/// "publish the  kit" compare equal.
pub fn title_key(title: &str) -> String {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt(id: &str, outcome: Option<DecisionOutcome>) -> DecisionOption {
        DecisionOption {
            id: id.to_string(),
            label: id.to_string(),
            pros: vec![],
            cons: vec![],
            outcome,
        }
    }

    fn decision(options: Vec<DecisionOption>) -> Decision {
        Decision {
            id: "decision_x".into(),
            title: "t".into(),
            question: "q".into(),
            created_by: "agent://a".into(),
            required_decider: "human://y".into(),
            status: "requested".into(),
            options,
            response_option_id: None,
            response_timestamp: None,
            responded_by: None,
        }
    }

    #[test]
    fn reject_option_resolves_to_rejected_not_approved() {
        let d = decision(vec![
            opt("approve", Some(DecisionOutcome::Approve)),
            opt("reject", Some(DecisionOutcome::Reject)),
        ]);
        assert_eq!(d.status_for_option("approve"), Some("approved"));
        assert_eq!(d.status_for_option("reject"), Some("rejected"));
    }

    #[test]
    fn option_without_outcome_is_answered() {
        let d = decision(vec![opt("keep", None)]);
        assert_eq!(d.status_for_option("keep"), Some("answered"));
    }

    #[test]
    fn unknown_option_is_rejected() {
        let d = decision(vec![opt("keep", None)]);
        assert_eq!(d.status_for_option("nope"), None);
    }

    #[test]
    fn same_question_ignores_case_punctuation_and_spacing() {
        let mut a = decision(vec![]);
        a.title = "Publish the awareness launch kit?".into();
        let mut b = a.clone();
        b.title = "  publish THE awareness   launch kit ".into();
        assert!(a.asks_same_as(&b));

        let mut other_decider = b.clone();
        other_decider.required_decider = "human://z".into();
        assert!(!a.asks_same_as(&other_decider));

        let mut other_title = b.clone();
        other_title.title = "Publish the German kit?".into();
        assert!(!a.asks_same_as(&other_title));
    }
}
