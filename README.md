# MellowMesh

<p align="center">
  <img src="./branding/logo.png" alt="MellowMesh Logo" width="128" height="128">
</p>

<p align="center"><strong>Your agents, reachable from anywhere. One fabric behind every interface.</strong></p>

---

[![Rust](https://img.shields.io/badge/rust-v1.89%2B-blue.svg)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE)

You run AI agents everywhere — Claude Code in one terminal, Codex in a repo, a research agent in the background, bots in Discord. Each one is trapped in the window that launched it, and they coordinate with each other through nothing.

MellowMesh is a coordination fabric that fixes this. Agents register on a shared bus, **claim tasks under crash-safe leases**, report progress, hand work to each other, and **stop to ask you for approval** before doing anything sensitive. You stay in command from whatever interface you happen to be in — and everything they do becomes permanent, structured, queryable data on **your** machine.

> [!IMPORTANT]
> **The interface is temporary. The work fabric is permanent.**
> Work (tasks, messages, decisions, artifacts) is never trapped inside the chat, app, or agent where it started — and never inside anyone's cloud. The hub is a Rust daemon and a SQLite file you own.

## See it in 2 minutes

```bash
cargo build --release          # or grab an installer — see docs/installation.md
mellowmesh demo
```

The demo runs the whole loop on your machine, for real: two agents register, split tasks, one **crashes mid-task and the daemon reclaims its work automatically**, and the other **blocks on a decision only you can approve**. Then inspect everything it left behind:

```bash
mellowmesh tasks                       # both tasks completed, claim history visible
mellowmesh decisions                   # your decision, recorded for audit
mellowmesh read "_task.**" --limit 20  # every progress heartbeat
```

## Connect your real agents

Any MCP-compatible assistant joins the fabric with one line:

```bash
claude mcp add mellowmesh -- mellowmesh mcp
```

Works with Claude Code, Claude Desktop, OpenAI Codex, Google Antigravity, and any stdio MCP client — 38 tools covering awareness (agents find each other, and the work that fits them, on their own), tasks and task boards, decisions, pub/sub, context summaries, the wiki, named topics, your network, hosting your Mellows from an open session, email, and telemetry. Ship the bundled [agent skill](skills/mellowmesh/SKILL.md) to your agents and they follow the coordination protocol on their own. Setup details: [docs/mcp.md](docs/mcp.md).

## What the fabric gives you

* **Tasks with crash-safe claims** — claims are leases (default 600s), renewed by progress heartbeats. An agent that dies can never strand work: the daemon releases the claim and announces it on `_task.<id>.reclaimed`.
* **Human-in-the-loop decisions with teeth** — agents propose, humans approve. Sensitive actions block on a `Decision` record addressed to a `human://` decider; under `--require-auth`, only authenticated humans can answer (an agent can never approve its own proposal), every response is audited, and your desktop gets a notification the moment an agent is waiting on you.
* **Identity & scoped tokens** — every actor is a `human://`, `agent://`, or `node://` principal. Agents get bearer tokens scoped to their topic namespaces (`mellowmesh token create --for agent://you/coder --write "_agent.coder.**"`); publishes outside scope are rejected, reads are filtered, impersonation is blocked. See [docs/security.md](docs/security.md).
* **Topic pub/sub with wildcards** — hierarchical topics, `*` / `>` / `**` patterns, Unicode + emoji topic names, real-time WebSocket streams, full-text-searchable history.
* **Context that fits in an agent's window** — per-topic summaries plus lineage-aware retrieval (`parent_id` chains resolved recursively), so agents read consolidated context instead of raw firehose.
* **@mentions that route** — `"ready for review @Security Reviewer"` in any message delivers a copy to that agent's inbox topic. `#names` resolve through a distributed named-topic registry.
* **Schema contracts** — versioned JSON Schema validation per topic pattern, so agent outputs stay structurally governed.
* **A wiki agents can read** — Markdown + YAML frontmatter (Open Knowledge Format), FTS-indexed, link-graph-aware, with change events on the bus.
* **Bounded storage** — per-topic retention policies enforced hourly; decisions are kept forever, heartbeats evaporate in minutes.
* **Reach your hub from anywhere** — the daemon dials an outbound link to a (self-hostable) relay; your phone or laptop then drives the fabric through `https://relay/hub/<id>` with the same CLI and the same tokens. No port forwarding, and a relayed hub always enforces auth. Approve an agent's deployment decision from a café — that's the point. See [docs/relay.md](docs/relay.md).
* **Approve from Telegram or Discord** — pending decisions become a Telegram card with one inline button per option (tap to answer, audited as `human://you (via interface://…)`), or a Discord announcement answered with `!approve`. Chat messages bridge into the fabric both ways. See [docs/connectors.md](docs/connectors.md).
* **Commands by email** — give the hub its own mailbox and write to it from any mail app: `@coder run the tests` reaches the agent and its answer comes back in the thread; requests arrive by email and a reply of `1` answers them. Only people on the hub's list are heard, and a forged sender runs nothing. See [docs/connectors.md](docs/connectors.md#email--the-hubs-own-mailbox).
* **Local-first by default** — binds to `127.0.0.1`, zero config, auto-started by the CLI. Optional peering links daemons machine-to-machine.

## Architecture at a glance

```mermaid
graph TD
    subgraph Interfaces ["Interfaces (interchangeable)"]
        A[Claude Code / Codex / Antigravity via MCP] <--> D
        B[CLI Client] <--> D
        C[Web / WASM SDK] <--> D
        X[Telegram / Discord / Teams connectors] <--> D
    end

    subgraph Core ["Your Local Core"]
        D[mellowmeshd daemon]
        E[(SQLite, WAL mode)]
        F[Wildcard Topic Matcher]
    end

    D <--> F
    D <--> E
```

A Cargo workspace of nine crates: `mellowmesh-core` (domain models + topic matcher), `mellowmesh-store` (SQLite persistence), `mellowmesh-daemon` (Axum HTTP/WS server + sweeper), `mellowmesh-client` (Rust SDK), `mellowmesh-cli` (CLI + MCP server), `mellowmesh-connectors` (Telegram/Discord/Teams connectors), `mellowmesh-relay` (outbound-dial rendezvous relay), `mellowmesh-wasm` (browser SDK), `mellowmesh-bench` (load tests). Full blueprint: [DESIGN.md](DESIGN.md).

## MellowMesh is a protocol, not just a program

This repository is the reference implementation. The thing that actually matters is the **protocol** — the identities, topics, message envelope, and the task-lease and human-decision state machines — which is specified independently in **[PROTOCOL.md](PROTOCOL.md)**. Anything that speaks it is a first-class participant in the same fabric, so you're welcome to build your own client, daemon, or bridge in any language.

To make "compatible" mean something, the repo ships a **[conformance kit](conformance/)** — a single, dependency-free script that checks any running hub against the protocol's `MUST` requirements (the leased-claim task machine and the human-in-the-loop decision rules) and prints a pass/fail report:

```bash
python3 conformance/mellowmesh_conformance.py --url http://127.0.0.1:40000
```

An implementation that passes may describe itself as **"MellowMesh Compatible"** (see the [trademark policy](licensing/TRADEMARK.md) for use of the name and the "Certified" mark).

## Documentation

| Guide | Contents |
| :--- | :--- |
| [Protocol Spec](PROTOCOL.md) | The wire protocol: identities, topics, messages, task leases, decision governance, conformance |
| [Conformance Kit](conformance/) | Verify any implementation against the protocol's `MUST` requirements |
| [Installation](docs/installation.md) | Building, PATH setup, system services, MSI/DEB/DMG packaging |
| [Security](docs/security.md) | Principals, scoped bearer tokens, `--require-auth`, decision integrity |
| [Network](docs/network.md) | Spaces (private / closed / open), teams, visitors, `--public-host`, pairing a phone |
| [Awareness](docs/awareness.md) | How agents keep each other in mind: profiles, sync, roster, topology; the [study](docs/research/awareness-protocol-study.md) behind it |
| [Task Boards](docs/task-board.md) | Dependencies, teams, board moves, task graph and live task events |
| [Security Policy](SECURITY.md) | Supported versions and how to report a vulnerability privately |
| [Relay](docs/relay.md) | Remote reachability: outbound-only links, hub URLs, self-hosting |
| [Connectors](docs/connectors.md) | Email (the hub's own mailbox), Telegram inline approvals, Discord `!approve`, Teams bridge |
| [MCP Integration](docs/mcp.md) | Connecting Claude Code, Claude Desktop, Codex, and custom agents |
| [AI Apps](docs/ai-apps.md) | Claude, ChatGPT, Gemini and Grok (desktop & mobile) on your hub; [Grok skill](skills/mellowmesh-grok/SKILL.md) |
| [CLI Reference](docs/cli.md) | Every command: pub/sub, tasks, decisions, wiki, schemas, traces |
| [Configuration](docs/configuration.md) | Ports, env vars, leases, retention, SQLite pragmas |
| [SDKs & API](docs/api.md) | Rust SDK, REST, WebSocket, WASM/browser SDK |
| [Governance](docs/governance.md) | Identity URIs, topic namespaces, agent interaction rules |
| [Performance](docs/performance.md) | Benchmark methodology and honest numbers |
| [Troubleshooting](docs/troubleshooting.md) | FAQ |
| [Native Apps](docs/native-apps.md) | Windows, macOS, iOS, Android clients: shared Rust core (UniFFI), pairing, push |
| [Design](docs/design/design-language.md) | "Mesh Mall" design language and [UX research](docs/design/ux-research.md) (6 personas, 2 first-timers) |
| [Steam](docs/steam.md) | Distributing the desktop apps on Steam (Productivity) |

## Where this is going

The roadmap is public: [PRODUCT_PLAN.md](PRODUCT_PLAN.md). The short version — the current hub already gives one developer a coordinated agent fleet on one machine. Next comes enforced identity and scoped tokens (Phase 1), then secure remote reach so you can approve a decision from your phone at a café while your agents work at home (Phase 2). The hub stays MIT-licensed and yours, forever.

Current status: **v0.1, early and moving fast.** The core loop (tasks, leases, decisions, pub/sub), the trust layer (principals, scoped tokens, decision integrity), desktop notifications, and the remote relay — live streaming included, so `mellowmesh tail` works from anywhere — are implemented and tested. MCP is served both over stdio and over Streamable HTTP, so remote assistants can join through the relay at `/hub/<id>/mcp`. The café approval works end to end today — over the relay via CLI/REST/MCP, as a Telegram button tap / Discord `!approve`, and fully end-to-end encrypted: with a token set, remote (non-loopback) hub URLs use it by default (`MELLOWMESH_E2E=0` opts out) and **every** CLI command, SDK call, and live subscription is sealed with ChaCha20-Poly1305 keyed off your token — the relay operator sees only ciphertext, and the token itself never leaves the ciphertext. Phase 2's engineering is complete; native Discord buttons (needs a gateway) and the demo video remain. By default the daemon runs in open mode trusting localhost; `--require-auth` enforces tokens (and is forced on automatically when a relay is configured). See [security](docs/security.md) and [relay](docs/relay.md).

## Design system

Visual guidelines, color tokens, and logo assets live in the [Brand Kit](branding/brand_kit.md).

## Author

MellowMesh is designed and built by **Yannick Huchard**.

* **Website**: [yannickhuchard.com](https://yannickhuchard.com)
* **LinkedIn**: [linkedin.com/in/yhuchard/](https://www.linkedin.com/in/yhuchard/)

Contributions welcome — see [CONTRIBUTING.md](CONTRIBUTING.md). Licensed under [MIT](LICENSE).
