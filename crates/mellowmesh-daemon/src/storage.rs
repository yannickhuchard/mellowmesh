//! What the hub keeps of each message, by topic: its words (queryable),
//! only its size and sender (metadata), or nothing once delivered
//! (ephemeral). The first rule whose pattern matches the topic decides;
//! topics no rule covers keep metadata only for 7 days.
//!
//! The rule of thumb: what people and agents write *for each other to
//! read later* (forum, projects, team rooms, mailboxes, artifacts,
//! decisions) keeps its words; signals and scratch work do not.

use mellowmesh_core::persistence::{PersistenceConfig, PersistenceMode, PersistencePolicy};

/// The storage rules of a hub.
pub fn hub_persistence() -> PersistenceConfig {
    let default_policy = PersistencePolicy {
        mode: PersistenceMode::Metadata,
        retention: "7d".to_string(),
        max_message_size: None,
        sync: false,
    };
    let rules = vec![
        (
            "_system.presence.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Ephemeral,
                retention: "5m".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_agent.*.heartbeat".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Ephemeral,
                retention: "1m".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_agent.*.status".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Metadata,
                retention: "24h".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        // A group's one thread, kept like the conversations it gathers.
        (
            crate::groups::THREAD_PATTERN.to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Queryable,
                retention: "180d".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_agent.**.inbox".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Queryable,
                retention: "30d".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        // The other half of a conversation: without it a reply reloaded
        // from history reads "Metadata-only: size=…" instead of its words.
        (
            "_agent.**.outbox".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Queryable,
                retention: "30d".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_agent.*.stream.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Ephemeral,
                retention: "30s".to_string(),
                max_message_size: Some("4KB".to_string()),
                sync: false,
            },
        ),
        (
            "_agent.*.scratch.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Ephemeral,
                retention: "10m".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_task.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::EventLog,
                retention: "90d".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_flow.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::EventLog,
                retention: "180d".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_decision.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Queryable,
                retention: "forever".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        // What agents make for each other: a draft is read by its reviewer,
        // a translation by its editor. Kept with its words, never purged.
        (
            "_artifact.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Queryable,
                retention: "policy".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_project.*.architecture.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Queryable,
                retention: "365d".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        // Where the work is talked about: a project's kick-off, a team's
        // room. Kept with its words like the forum (after the architecture
        // rule above, which keeps decisions on design longer).
        (
            "_project.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Queryable,
                retention: "180d".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_team.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Queryable,
                retention: "180d".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
        (
            "_forum.**".to_string(),
            PersistencePolicy {
                mode: PersistenceMode::Queryable,
                retention: "180d".to_string(),
                max_message_size: None,
                sync: false,
            },
        ),
    ];
    PersistenceConfig {
        default: default_policy,
        rules,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(topic: &str) -> PersistenceMode {
        hub_persistence().resolve(topic).mode
    }

    #[test]
    fn what_is_written_for_others_keeps_its_words() {
        for topic in [
            // A project's kick-off and its talk.
            "_project.launch",
            "_project.launch.tasks",
            // A draft for its reviewer, a translation for its editor.
            "_artifact.launch-announcement-en",
            "_artifact.order.invoice",
            // A team's room.
            "_team.home.chat",
            "_forum.general",
            "_agent.yannick.opus.inbox",
            "_agent.yannick.opus.outbox",
            "_decision.decision_1.requested",
            "_group.g1.thread",
        ] {
            assert_eq!(mode(topic), PersistenceMode::Queryable, "{topic}");
        }
    }

    #[test]
    fn signals_and_unknown_topics_do_not() {
        assert_eq!(mode("_system.presence.agent"), PersistenceMode::Ephemeral);
        assert_eq!(mode("_agent.coder.heartbeat"), PersistenceMode::Ephemeral);
        assert_eq!(mode("_agent.coder.status"), PersistenceMode::Metadata);
        assert_eq!(mode("_task.t1.claimed"), PersistenceMode::EventLog);
        assert_eq!(mode("something.else"), PersistenceMode::Metadata);
    }

    #[test]
    fn the_more_specific_rule_comes_first() {
        let config = hub_persistence();
        assert_eq!(
            config
                .resolve("_project.billing.architecture.adr1")
                .retention,
            "365d"
        );
        assert_eq!(config.resolve("_project.billing").retention, "180d");
        assert_eq!(
            config.resolve("_artifact.launch-faq").retention,
            "policy",
            "artifacts are never purged"
        );
    }
}
