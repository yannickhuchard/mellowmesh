use clap::{Args, Parser, Subcommand};
use mellowmesh_client::MellowMeshClient;

mod commands;
mod email_cmds;
mod mcp;
mod network_cmds;

#[derive(Parser, Debug, Clone)]
#[command(
    name = "mellowmesh",
    version,
    about = "MellowMesh Intelligent Coordination CLI"
)]
struct Cli {
    /// Port of the local daemon (also read from MELLOWMESH_PORT)
    #[arg(short, long, env = "MELLOWMESH_PORT", default_value_t = 40000)]
    port: u16,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug, Clone)]
enum Commands {
    /// Daemon management
    Daemon(DaemonArgs),

    /// Get daemon status
    Status,

    /// List all distinct topics
    Topics,

    /// Publish a message to a topic
    Publish { topic: String, body: String },

    /// Read messages from a topic or pattern
    Read {
        topic: String,
        #[arg(short, long, default_value_t = 20)]
        limit: usize,
    },

    /// Tail a topic pattern (WebSocket streaming)
    Tail { pattern: String },

    /// Agent management
    Agent(AgentCmd),

    /// Named topic mapping management
    NamedTopic(NamedTopicCmd),

    /// List registered agents
    Agents,

    /// The awareness protocol: who is around, and the shape of the network
    Awareness {
        /// peers (default): the roster; topology: ties, clusters, bridges and gaps; briefing: what a plugin is told at load
        #[arg(default_value = "peers")]
        view: String,
        /// See it as one of your agents (agent://<owner>/<name>)
        #[arg(long = "as")]
        as_agent: Option<String>,
        /// Print the raw JSON
        #[arg(long)]
        json: bool,
    },

    /// Task management
    Task(TaskCmd),

    /// List all tasks
    Tasks,

    /// Claim an open task
    Claim {
        task_id: String,
        #[arg(short, long)]
        agent: String,
        /// Claim lease duration in seconds (default 600). The claim is
        /// auto-released if it expires without a progress heartbeat.
        #[arg(long)]
        lease_seconds: Option<u64>,
    },

    /// Complete a claimed task
    Complete { task_id: String },

    /// Decision management
    Decision(DecisionCmd),

    /// List all decisions
    Decisions,

    /// Respond to a decision request
    Respond {
        decision_id: String,
        option_id: String,
    },

    /// Display messages in a forum-like view grouped by topic
    Forum { pattern: Option<String> },

    /// Search message history
    Search { query: String },

    /// Trace management
    Trace(TraceCmd),

    /// List all trace sessions
    Traces,

    /// View daemon metrics
    Metrics,

    /// Wiki management
    Wiki(WikiCmd),

    /// Schema management (Contracts)
    Schema(SchemaCmd),

    /// Bearer token management (authentication)
    Token(TokenCmd),

    /// Your network: name and default access for topics in no space
    Network(NetworkCmd),

    /// Notes between AIs: which helpers' mailboxes invited AIs may write to
    Mail(MailCmd),

    /// The hub's own mailbox: commands and requests by email
    Email(EmailCmd),

    /// Spaces: topic patterns with private / closed / open access
    Space(SpaceCmd),

    /// Teams of people and helpers (each gets a closed team room)
    Team(TeamCmd),

    /// Check what someone may do on a topic
    Access(AccessCmd),

    /// Invite an AI in one link: grok, chatgpt, claude, gemini, mistral, or
    /// any AI with --name (OpenBot, Buzz, your bot). Paste the link in its
    /// chat; it opens it and connects with its own limited key.
    Invite {
        /// grok, chatgpt, claude, gemini or mistral (or another catalog id)
        ai: Option<String>,
        /// Another AI's name, which becomes its identity
        #[arg(long)]
        name: Option<String>,
    },

    /// Pair a phone: print a QR code to scan with the MellowMesh app and
    /// wait for it to connect. Without --url the hub listens on this
    /// computer's local network address and the phone joins over Wi-Fi.
    Pair {
        /// Device name (labels its token)
        #[arg(long)]
        name: Option<String>,
        /// Address the device will use instead of the local network, e.g. a
        /// tunnel (https://x.trycloudflare.com)
        #[arg(long)]
        url: Option<String>,
        /// Print the code and exit without waiting for the device
        #[arg(long)]
        no_wait: bool,
    },

    /// Paired devices (phones): list them, or remove one
    Devices(DevicesCmd),

    /// Send an end-to-end encrypted request through a relay (relay sees only
    /// ciphertext). Requires MELLOWMESH_URL and MELLOWMESH_TOKEN.
    E2e {
        /// HTTP method (GET, POST, DELETE, ...)
        method: String,
        /// Path with optional query, e.g. /decisions or /tasks
        path: String,
        /// Optional JSON body for POST/PUT
        body: Option<String>,
    },

    /// Run a guided two-agent coordination demo on the local fabric
    Demo,

    /// Start Model Context Protocol (MCP) server
    Mcp,

    /// Open the developer console in your browser, signed in as the owner
    Dashboard,
}

#[derive(Args, Debug, Clone)]
pub struct DevicesCmd {
    #[command(subcommand)]
    pub action: Option<DevicesAction>,
}

#[derive(Subcommand, Debug, Clone)]
pub enum DevicesAction {
    /// List paired and pending devices (the default)
    List,
    /// Remove a device: its token stops working
    Remove {
        /// Device id (tok_...), from `mellowmesh devices`
        id: String,
    },
}

#[derive(Args, Debug, Clone)]
pub struct TokenCmd {
    #[command(subcommand)]
    pub action: TokenAction,
}

#[derive(Subcommand, Debug, Clone)]
pub enum TokenAction {
    /// Create a scoped bearer token for a principal
    Create {
        /// Principal URI the token authenticates as (e.g. agent://yannick/coder)
        #[arg(long = "for")]
        principal: String,
        /// Optional display name for the principal
        #[arg(long)]
        name: Option<String>,
        /// Topic patterns the token may read (repeatable; default: **)
        #[arg(long = "read", short = 'r')]
        read_scopes: Vec<String>,
        /// Topic patterns the token may write (repeatable; default: **)
        #[arg(long = "write", short = 'w')]
        write_scopes: Vec<String>,
    },
    /// List issued tokens (hashes are never shown)
    List,
    /// Revoke a token by its id (tok_...)
    Revoke { id: String },
}

#[derive(Args, Debug, Clone)]
struct NetworkCmd {
    #[command(subcommand)]
    action: NetworkAction,
}

#[derive(Subcommand, Debug, Clone)]
enum NetworkAction {
    /// Show the network, its spaces and teams
    Show,
    /// Change the network name or default access
    Set {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        description: Option<String>,
        /// Access for topics in no space: closed or open
        #[arg(long = "default")]
        default_access: Option<String>,
        /// Whether visitors may post on uncovered topics (open network)
        #[arg(long)]
        visitor_write: Option<bool>,
    },
}

#[derive(Args, Debug, Clone)]
struct MailCmd {
    #[command(subcommand)]
    action: MailAction,
}

#[derive(Subcommand, Debug, Clone)]
enum MailAction {
    /// Show the network rule and each invited AI's rule
    Show,
    /// Set the rule: `any` (default), `only --box coder --box reviewer`, or
    /// `none`. With --for, the rule is that AI's own; `--for grok network`
    /// gives it the network rule again.
    Set {
        /// any, only, none (or `network` with --for)
        rule: Option<String>,
        /// A helper whose mailbox accepts notes (repeatable, with `only`)
        #[arg(long = "box")]
        boxes: Vec<String>,
        /// An invited AI (e.g. grok) to give a rule of its own
        #[arg(long = "for")]
        for_ai: Option<String>,
    },
}

#[derive(Args, Debug, Clone)]
struct EmailCmd {
    #[command(subcommand)]
    action: EmailAction,
}

#[derive(Subcommand, Debug, Clone)]
enum EmailAction {
    /// Show the mailbox, its status and who may write to it
    Show,
    /// Give the hub its mailbox, or change it. Servers are filled in from
    /// the address for common providers (Gmail, iCloud, Fastmail, ...).
    Set {
        /// The hub's own address (a dedicated one is best)
        #[arg(long)]
        address: Option<String>,
        /// Your own address: you may then give commands by email
        #[arg(long)]
        me: Option<String>,
        /// Login, when it differs from the address
        #[arg(long)]
        login: Option<String>,
        /// Reading server, host:port[:tls|starttls|none]
        #[arg(long)]
        imap: Option<String>,
        /// Sending server, host:port[:tls|starttls|none]
        #[arg(long)]
        smtp: Option<String>,
        /// Folder to read (default INBOX)
        #[arg(long)]
        folder: Option<String>,
        /// Read the mailbox every N seconds (10 to 3600)
        #[arg(long)]
        every: Option<u64>,
        /// Email requests to decide: on or off
        #[arg(long)]
        decisions: Option<String>,
        /// Email me when an agent mentions me: on or off
        #[arg(long)]
        mentions: Option<String>,
        /// Accept the sender's provider's proof (DMARC/DKIM): on or off
        #[arg(long = "trust-provider")]
        trust_provider: Option<String>,
        /// The server name the hub's provider writes in
        /// Authentication-Results (mx.google.com for Gmail, filled in);
        /// "" to believe no provider
        #[arg(long = "provider-id")]
        provider_id: Option<String>,
        /// Read the app password from standard input (one line)
        #[arg(long = "password-stdin")]
        password_stdin: bool,
        /// Remove the saved app password
        #[arg(long = "forget-password")]
        forget_password: bool,
    },
    /// Turn email on: the hub reads its inbox and sends
    On,
    /// Turn email off
    Off,
    /// Open the inbox and send yourself a test email
    Check,
    /// Let an address give commands by email
    Allow {
        address: String,
        /// The person it belongs to (default: you)
        #[arg(long = "as")]
        person: Option<String>,
    },
    /// Stop an address from giving commands by email
    Forget { address: String },
    /// Email a person on the hub's list
    Send {
        /// A person (human://...) or one of their listed addresses
        #[arg(long)]
        to: String,
        #[arg(long)]
        subject: String,
        /// The text
        #[arg(required = true)]
        body: Vec<String>,
    },
}

#[derive(Args, Debug, Clone)]
struct SpaceCmd {
    #[command(subcommand)]
    action: SpaceAction,
}

#[derive(Args, Debug, Clone)]
struct SpaceFields {
    /// Display name
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    description: Option<String>,
    /// Topic pattern (repeatable; replaces the list on `set`)
    #[arg(long = "pattern")]
    patterns: Vec<String>,
    /// private, closed or open
    #[arg(long)]
    access: Option<String>,
    /// Member principal URI (repeatable; replaces the list on `set`)
    #[arg(long = "member")]
    members: Vec<String>,
    /// Team id (repeatable; replaces the list on `set`)
    #[arg(long = "team")]
    teams: Vec<String>,
}

#[derive(Subcommand, Debug, Clone)]
enum SpaceAction {
    /// Create a space
    Add {
        id: String,
        #[command(flatten)]
        fields: SpaceFields,
        /// Share this space with peers
        #[arg(long)]
        peers: bool,
        /// Let visitors post (open spaces)
        #[arg(long)]
        visitor_write: bool,
    },
    /// List spaces
    List,
    /// Change a space (only the given fields)
    Set {
        id: String,
        #[command(flatten)]
        fields: SpaceFields,
        #[arg(long)]
        peers: Option<bool>,
        #[arg(long)]
        visitor_write: Option<bool>,
    },
    /// Remove a space
    Remove { id: String },
}

#[derive(Args, Debug, Clone)]
struct TeamCmd {
    #[command(subcommand)]
    action: TeamAction,
}

#[derive(Subcommand, Debug, Clone)]
enum TeamAction {
    /// Create a team (and its closed team space team-<id>)
    Add {
        id: String,
        #[arg(long)]
        name: Option<String>,
        /// Color like '#10B981'
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        description: Option<String>,
    },
    /// List teams
    List,
    /// Remove a team and its team space
    Remove { id: String },
    /// Manage team members
    Member(TeamMemberCmd),
}

#[derive(Args, Debug, Clone)]
struct TeamMemberCmd {
    #[command(subcommand)]
    action: TeamMemberAction,
}

#[derive(Subcommand, Debug, Clone)]
enum TeamMemberAction {
    /// Add a member (or change their role)
    Add {
        team: String,
        principal: String,
        /// owner, admin or member
        #[arg(long, default_value = "member")]
        role: String,
    },
    /// Remove a member
    Remove { team: String, principal: String },
}

#[derive(Args, Debug, Clone)]
struct AccessCmd {
    #[command(subcommand)]
    action: AccessAction,
}

#[derive(Subcommand, Debug, Clone)]
enum AccessAction {
    /// What a principal (default: a visitor) may do on a topic
    Check {
        topic: String,
        /// Principal URI (omit for a visitor without a token)
        #[arg(long = "as")]
        principal: Option<String>,
    },
}

#[derive(Args, Debug, Clone)]
struct DaemonArgs {
    #[command(subcommand)]
    action: DaemonAction,
}

#[derive(Subcommand, Debug, Clone)]
enum DaemonAction {
    /// Start the local daemon
    Start,
    /// Stop the local daemon (graceful shutdown, then the PID in mellowmeshd.pid)
    Stop {
        /// Skip the graceful shutdown and kill the PID recorded in
        /// mellowmeshd.pid immediately
        #[arg(short, long)]
        force: bool,
    },
    /// Gracefully stop the daemon and restart it
    Restart,
    /// Stop the daemon and delete the local database
    Clean,
}

#[derive(Args, Debug, Clone)]
struct AgentCmd {
    #[command(subcommand)]
    action: AgentAction,
}

#[derive(Subcommand, Debug, Clone)]
enum AgentAction {
    /// Register a new agent
    Register {
        id: String,
        #[arg(long)]
        owner: String,
        #[arg(long, default_value = "human-piloted")]
        mode: String,
        #[arg(long = "capability", short = 'c')]
        capabilities: Vec<String>,
    },
}

#[derive(Args, Debug, Clone)]
struct NamedTopicCmd {
    #[command(subcommand)]
    action: NamedTopicAction,
}

#[derive(Subcommand, Debug, Clone)]
enum NamedTopicAction {
    /// Register or update a named topic mapping
    Register {
        /// Short human-friendly name (e.g. "Mario Galaxy")
        name: String,
        /// Real target topic path (e.g. "_forum.games.mario galaxy")
        topic: String,
    },
    /// List all registered named topics
    List,
    /// Remove a registered named topic mapping
    Remove {
        /// Short human-friendly name to remove
        name: String,
    },
}

#[derive(Args, Debug, Clone)]
struct TaskCmd {
    #[command(subcommand)]
    action: TaskAction,
}

#[derive(Subcommand, Debug, Clone)]
enum TaskAction {
    /// Create a new task
    Create {
        #[arg(long)]
        title: String,
        #[arg(long = "topic", short = 't')]
        topics: Vec<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long = "capability", short = 'c')]
        capabilities: Vec<String>,
        #[arg(long, default_value = "medium")]
        priority: String,
        #[arg(long)]
        created_by: Option<String>,
        /// Task id that must be completed first (repeatable)
        #[arg(long = "depends-on")]
        depends_on: Vec<String>,
        /// Team id the task belongs to
        #[arg(long)]
        team: Option<String>,
    },
    /// Update a task (status, assignee, priority, dependencies, team, text)
    Update {
        id: String,
        /// open, in_progress, blocked, completed or cancelled
        #[arg(long)]
        status: Option<String>,
        /// Assignee principal URI ('' clears it)
        #[arg(long)]
        assign: Option<String>,
        #[arg(long)]
        priority: Option<String>,
        /// Replace the dependencies (repeatable)
        #[arg(long = "depends-on")]
        depends_on: Vec<String>,
        /// Remove every dependency
        #[arg(long, conflicts_with = "depends_on")]
        no_deps: bool,
        /// Team id ('' clears it)
        #[arg(long)]
        team: Option<String>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        description: Option<String>,
    },
    /// Show the task board (To do / Claimed / Doing / Waiting / Done)
    Board {
        /// Only tasks you created, are assigned or claimed
        #[arg(long, conflicts_with_all = ["agent", "team"])]
        mine: bool,
        /// Only tasks assigned to or claimed by this principal
        #[arg(long, conflicts_with = "team")]
        agent: Option<String>,
        /// Only tasks of this team
        #[arg(long)]
        team: Option<String>,
    },
}

#[derive(Args, Debug, Clone)]
struct DecisionCmd {
    #[command(subcommand)]
    action: DecisionAction,
}

#[derive(Subcommand, Debug, Clone)]
enum DecisionAction {
    /// Create a new decision request
    Create {
        #[arg(long)]
        title: String,
        #[arg(long)]
        question: String,
        #[arg(long)]
        created_by: String,
        #[arg(long)]
        decider: String,
        /// Option label (repeatable). Prefix with `approve:`, `reject:` or
        /// `neutral:` to set its outcome, e.g. `--option "approve:Ship it"
        /// --option "reject:Hold"`; only approve/reject options make the
        /// decision resolve to approved/rejected (plain labels: answered).
        #[arg(long = "option", short = 'o')]
        options: Vec<String>,
    },
}

#[derive(Args, Debug, Clone)]
pub struct TraceCmd {
    #[command(subcommand)]
    pub action: TraceAction,
}

#[derive(Subcommand, Debug, Clone)]
pub enum TraceAction {
    /// Enable dynamic trace session
    Enable {
        target: String,
        #[arg(long, default_value = "agent")]
        target_type: String,
        #[arg(long, default_value = "cognitive")]
        level: String,
        #[arg(long, default_value = "15m")]
        duration: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long, default_value = "human://cli")]
        enabled_by: String,
    },
    /// Disable an active trace session
    Disable { id: String },
}

#[derive(Args, Debug, Clone)]
pub struct WikiCmd {
    #[command(subcommand)]
    pub action: WikiAction,
}

#[derive(Subcommand, Debug, Clone)]
pub enum WikiAction {
    /// List all pages in a wiki namespace
    List {
        #[arg(long, default_value = "default")]
        wiki: String,
        #[arg(long)]
        doc_type: Option<String>,
        #[arg(long)]
        tag: Option<String>,
    },
    /// View a specific wiki page by relative path
    View {
        path: String,
        #[arg(long, default_value = "default")]
        wiki: String,
    },
    /// Search wiki pages using full-text search
    Search {
        query: String,
        #[arg(long, default_value = "default")]
        wiki: String,
        #[arg(long)]
        doc_type: Option<String>,
        #[arg(long)]
        tag: Option<String>,
    },
    /// Sync a wiki namespace with the local filesystem
    Sync {
        #[arg(long, default_value = "default")]
        wiki: String,
    },
}

#[derive(Args, Debug, Clone)]
pub struct SchemaCmd {
    #[command(subcommand)]
    pub action: SchemaAction,
}

#[derive(Subcommand, Debug, Clone)]
pub enum SchemaAction {
    /// Add or update a topic schema contract from a JSON file
    Add {
        /// Topic pattern (e.g. '_artifact.invoice.schema' or '_artifact.invoice.>')
        #[arg(long, short = 't')]
        topic: String,
        /// Schema version string (e.g. 'v1', 'v2', '1.0.0')
        #[arg(long, short = 'v')]
        version: String,
        /// Path to the JSON schema file
        #[arg(long, short = 'f')]
        file: String,
    },
    /// Pause validation for a schema version
    Pause {
        #[arg(long, short = 't')]
        topic: String,
        #[arg(long, short = 'v')]
        version: String,
    },
    /// Resume/activate validation for a schema version
    Resume {
        #[arg(long, short = 't')]
        topic: String,
        #[arg(long, short = 'v')]
        version: String,
    },
    /// Remove/delete a schema version
    Remove {
        #[arg(long, short = 't')]
        topic: String,
        #[arg(long, short = 'v')]
        version: String,
    },
    /// List all registered topic schemas
    List,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    // Match commands that don't need a running client first
    match &cli.command {
        Commands::Daemon(DaemonArgs {
            action: DaemonAction::Start,
        }) => {
            return commands::run_daemon_start(cli.port).await;
        }
        Commands::Daemon(DaemonArgs {
            action: DaemonAction::Stop { force },
        }) => {
            return commands::run_daemon_stop(cli.port, *force).await;
        }
        Commands::Daemon(DaemonArgs {
            action: DaemonAction::Restart,
        }) => {
            return commands::run_daemon_restart(cli.port).await;
        }
        Commands::Daemon(DaemonArgs {
            action: DaemonAction::Clean,
        }) => {
            return commands::run_daemon_clean(cli.port).await;
        }
        Commands::Status => {
            return commands::run_status(cli.port).await;
        }
        _ => {}
    }

    // Connect client (this will auto-start daemon if not running). On the
    // hub's own machine, with no MELLOWMESH_TOKEN, the CLI acts as the hub
    // owner (owner.token): token-less callers are not members of closed,
    // private or open spaces. `mellowmesh mcp` (an AI app) is unaffected.
    let client = MellowMeshClient::connect_with_port(cli.port).await?;
    let client = commands::as_local_human(&client);

    match cli.command {
        Commands::Topics => {
            commands::run_topics(&client).await?;
        }
        Commands::Publish { topic, body } => {
            commands::run_publish(&client, topic, body).await?;
        }
        Commands::Read { topic, limit } => {
            commands::run_read(&client, topic, limit).await?;
        }
        Commands::Tail { pattern } => {
            commands::run_tail(&client, pattern).await?;
        }
        Commands::Agent(AgentCmd {
            action:
                AgentAction::Register {
                    id,
                    owner,
                    mode,
                    capabilities,
                },
        }) => {
            commands::run_agent_register(&client, id, owner, mode, capabilities).await?;
        }
        Commands::NamedTopic(NamedTopicCmd { action }) => match action {
            NamedTopicAction::Register { name, topic } => {
                commands::run_named_topic_register(&client, name, topic).await?;
            }
            NamedTopicAction::List => {
                commands::run_named_topic_list(&client).await?;
            }
            NamedTopicAction::Remove { name } => {
                commands::run_named_topic_remove(&client, &name).await?;
            }
        },
        Commands::Agents => {
            commands::run_agents(&client).await?;
        }
        Commands::Awareness {
            view,
            as_agent,
            json,
        } => {
            commands::run_awareness(&client, &view, as_agent.as_deref(), json).await?;
        }
        Commands::Task(TaskCmd { action }) => match action {
            TaskAction::Create {
                title,
                topics,
                description,
                capabilities,
                priority,
                created_by,
                depends_on,
                team,
            } => {
                commands::run_task_create(
                    &client,
                    title,
                    topics,
                    description,
                    capabilities,
                    priority,
                    created_by,
                    depends_on,
                    team,
                )
                .await?;
            }
            TaskAction::Update {
                id,
                status,
                assign,
                priority,
                depends_on,
                no_deps,
                team,
                title,
                description,
            } => {
                network_cmds::run_task_update(
                    &client,
                    &id,
                    network_cmds::TaskUpdateArgs {
                        status,
                        assign,
                        priority,
                        depends_on,
                        no_deps,
                        team,
                        title,
                        description,
                    },
                )
                .await?;
            }
            TaskAction::Board { mine, agent, team } => {
                let scope = if mine {
                    Some("mine".to_string())
                } else if let Some(a) = agent {
                    Some(format!("agent:{a}"))
                } else {
                    team.map(|t| format!("team:{t}"))
                };
                network_cmds::run_task_board(&client, scope).await?;
            }
        },
        Commands::Tasks => {
            commands::run_tasks(&client).await?;
        }
        Commands::Claim {
            task_id,
            agent,
            lease_seconds,
        } => {
            commands::run_claim(&client, &task_id, &agent, lease_seconds).await?;
        }
        Commands::Complete { task_id } => {
            commands::run_complete(&client, &task_id).await?;
        }
        Commands::Decision(DecisionCmd {
            action:
                DecisionAction::Create {
                    title,
                    question,
                    created_by,
                    decider,
                    options,
                },
        }) => {
            commands::run_decision_create(&client, title, question, created_by, decider, options)
                .await?;
        }
        Commands::Decisions => {
            commands::run_decisions(&client).await?;
        }
        Commands::Respond {
            decision_id,
            option_id,
        } => {
            commands::run_respond(&client, &decision_id, &option_id).await?;
        }
        Commands::Forum { pattern } => {
            commands::run_forum(&client, pattern).await?;
        }
        Commands::Search { query } => {
            commands::run_search(&client, query).await?;
        }
        Commands::Trace(TraceCmd { action }) => match action {
            TraceAction::Enable {
                target,
                target_type,
                level,
                duration,
                reason,
                enabled_by,
            } => {
                commands::run_trace_enable(
                    &client,
                    &target_type,
                    &target,
                    &level,
                    &duration,
                    reason,
                    &enabled_by,
                )
                .await?;
            }
            TraceAction::Disable { id } => {
                commands::run_trace_disable(&client, &id).await?;
            }
        },
        Commands::Traces => {
            commands::run_traces(&client).await?;
        }
        Commands::Metrics => {
            commands::run_metrics(&client).await?;
        }
        Commands::Wiki(WikiCmd { action }) => match action {
            WikiAction::List {
                wiki,
                doc_type,
                tag,
            } => {
                commands::run_wiki_list(&client, &wiki, doc_type.as_deref(), tag.as_deref())
                    .await?;
            }
            WikiAction::View { path, wiki } => {
                commands::run_wiki_view(&client, &wiki, &path).await?;
            }
            WikiAction::Search {
                query,
                wiki,
                doc_type,
                tag,
            } => {
                commands::run_wiki_search(
                    &client,
                    &wiki,
                    &query,
                    doc_type.as_deref(),
                    tag.as_deref(),
                )
                .await?;
            }
            WikiAction::Sync { wiki } => {
                commands::run_wiki_sync(&client, &wiki).await?;
            }
        },
        Commands::Schema(SchemaCmd { action }) => match action {
            SchemaAction::Add {
                topic,
                version,
                file,
            } => {
                commands::run_schema_add(&client, &topic, &version, &file).await?;
            }
            SchemaAction::Pause { topic, version } => {
                commands::run_schema_status(&client, &topic, &version, "paused").await?;
            }
            SchemaAction::Resume { topic, version } => {
                commands::run_schema_status(&client, &topic, &version, "active").await?;
            }
            SchemaAction::Remove { topic, version } => {
                commands::run_schema_remove(&client, &topic, &version).await?;
            }
            SchemaAction::List => {
                commands::run_schema_list(&client).await?;
            }
        },
        Commands::Token(TokenCmd { action }) => {
            // Token administration is an owner action: on this machine use
            // the owner token automatically (unless MELLOWMESH_TOKEN is set).
            let admin = commands::as_local_human(&client);
            match action {
                TokenAction::Create {
                    principal,
                    name,
                    read_scopes,
                    write_scopes,
                } => {
                    commands::run_token_create(&admin, &principal, name, read_scopes, write_scopes)
                        .await?;
                }
                TokenAction::List => {
                    commands::run_token_list(&admin).await?;
                }
                TokenAction::Revoke { id } => {
                    commands::run_token_revoke(&admin, &id).await?;
                }
            }
        }
        Commands::Network(NetworkCmd { action }) => match action {
            NetworkAction::Show => network_cmds::run_network_show(&client).await?,
            NetworkAction::Set {
                name,
                description,
                default_access,
                visitor_write,
            } => {
                network_cmds::run_network_set(
                    &client,
                    name,
                    description,
                    default_access,
                    visitor_write,
                )
                .await?
            }
        },
        Commands::Mail(MailCmd { action }) => match action {
            MailAction::Show => network_cmds::run_mail_show(&client).await?,
            MailAction::Set {
                rule,
                boxes,
                for_ai,
            } => network_cmds::run_mail_set(&client, rule, boxes, for_ai).await?,
        },
        Commands::Email(EmailCmd { action }) => match action {
            EmailAction::Show => email_cmds::run_show(&client).await?,
            EmailAction::Set {
                address,
                me,
                login,
                imap,
                smtp,
                folder,
                every,
                decisions,
                mentions,
                trust_provider,
                provider_id,
                password_stdin,
                forget_password,
            } => {
                email_cmds::run_set(
                    &client,
                    email_cmds::SetArgs {
                        address,
                        me,
                        login,
                        imap,
                        smtp,
                        folder,
                        every,
                        decisions,
                        mentions,
                        trust_provider,
                        provider_id,
                        password_stdin,
                        forget_password,
                    },
                )
                .await?
            }
            EmailAction::On => email_cmds::run_switch(&client, true).await?,
            EmailAction::Off => email_cmds::run_switch(&client, false).await?,
            EmailAction::Check => email_cmds::run_check(&client).await?,
            EmailAction::Allow { address, person } => {
                email_cmds::run_allow(&client, &address, person).await?
            }
            EmailAction::Forget { address } => email_cmds::run_forget(&client, &address).await?,
            EmailAction::Send { to, subject, body } => {
                email_cmds::run_send(&client, &to, &subject, &body).await?
            }
        },
        Commands::Space(SpaceCmd { action }) => match action {
            SpaceAction::Add {
                id,
                fields,
                peers,
                visitor_write,
            } => {
                let args = space_args(fields, Some(peers), Some(visitor_write));
                network_cmds::run_space_add(&client, id, args).await?
            }
            SpaceAction::List => network_cmds::run_space_list(&client).await?,
            SpaceAction::Set {
                id,
                fields,
                peers,
                visitor_write,
            } => {
                let args = space_args(fields, peers, visitor_write);
                network_cmds::run_space_set(&client, id, args).await?
            }
            SpaceAction::Remove { id } => network_cmds::run_space_remove(&client, &id).await?,
        },
        Commands::Team(TeamCmd { action }) => match action {
            TeamAction::Add {
                id,
                name,
                color,
                description,
            } => network_cmds::run_team_add(&client, id, name, color, description).await?,
            TeamAction::List => network_cmds::run_team_list(&client).await?,
            TeamAction::Remove { id } => network_cmds::run_team_remove(&client, &id).await?,
            TeamAction::Member(TeamMemberCmd { action }) => match action {
                TeamMemberAction::Add {
                    team,
                    principal,
                    role,
                } => network_cmds::run_team_member_add(&client, &team, &principal, &role).await?,
                TeamMemberAction::Remove { team, principal } => {
                    network_cmds::run_team_member_remove(&client, &team, &principal).await?
                }
            },
        },
        Commands::Access(AccessCmd {
            action: AccessAction::Check { topic, principal },
        }) => network_cmds::run_access_check(&client, &topic, principal.as_deref()).await?,
        Commands::Invite { ai, name } => {
            email_cmds::run_invite(&client, ai.as_deref(), name.as_deref()).await?
        }
        Commands::Pair { name, url, no_wait } => {
            network_cmds::run_pair(&client, name, url, no_wait, cli.port).await?
        }
        Commands::Devices(DevicesCmd { action }) => match action {
            None | Some(DevicesAction::List) => network_cmds::run_devices(&client).await?,
            Some(DevicesAction::Remove { id }) => {
                network_cmds::run_device_remove(&client, &id).await?
            }
        },
        Commands::E2e { method, path, body } => {
            commands::run_e2e(&client, &method, &path, body).await?;
        }
        Commands::Demo => {
            commands::run_demo(&client).await?;
        }
        Commands::Mcp => {
            mcp::run_mcp_server(cli.port).await?;
        }
        Commands::Dashboard => {
            commands::run_dashboard(cli.port)?;
        }
        _ => unreachable!(),
    }

    Ok(())
}

fn space_args(
    fields: SpaceFields,
    peers: Option<bool>,
    visitor_write: Option<bool>,
) -> network_cmds::SpaceArgs {
    network_cmds::SpaceArgs {
        name: fields.name,
        description: fields.description,
        patterns: fields.patterns,
        access: fields.access,
        members: fields.members,
        teams: fields.teams,
        peers,
        visitor_write,
    }
}
