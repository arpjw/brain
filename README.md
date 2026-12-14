<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/wordmark-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/wordmark-light.svg">
  <img alt="brain" src="docs/assets/wordmark-light.svg" width="230">
</picture>

### One memory. Any agent.

*Agents are interchangeable. Their accumulated knowledge should not be.*

[![CI](https://github.com/arpjw/brain/actions/workflows/ci.yml/badge.svg)](https://github.com/arpjw/brain/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-edition%202024-orange.svg)](Cargo.toml)
[![Contributions welcome](https://img.shields.io/badge/contributions-welcome-brightgreen.svg)](#contributing)

[Quickstart](#quickstart) · [How it works](#how-it-works) · [Integrations](#integrations) · [Benchmarks](#benchmarks) · [Contributing](#contributing)

</div>

---

Ever spent a couple of hours working with Codex, switched to Antigravity (or another coding agent), and had to re-explain the whole architecture, what you already tried, and why it failed?

Same.

`brain` gives your coding agents a shared memory that lives on your machine. Architectural decisions, failed attempts, project constraints, and unfinished checkpoints survive across sessions, models, and harnesses.

No cloud account. No mandatory API keys. Just a small Rust binary and a local SQLite database.

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/cross-agent-flow-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/cross-agent-flow-light.svg">
    <img alt="Cross-agent memory flow across Codex, Antigravity, and other harnesses" src="docs/assets/cross-agent-flow-light.svg" width="840">
  </picture>
</div>

## Quickstart

Requires a local Rust toolchain (`cargo` / `rustc`). Prebuilt release binaries are not published yet.

```bash
git clone https://github.com/arpjw/brain.git
cd brain

cargo install --path crates/brain-cli --locked

brain init
brain doctor
```

### Connect an agent

Use the absolute path to `brain` (e.g., `~/.cargo/bin/brain`) so GUI apps and non-login shells always find it:

```bash
# Codex (adds [mcp_servers.brain] to ~/.codex/config.toml)
codex mcp add brain -- "$(which brain)" mcp --harness codex

# Antigravity (adds mcpServers.brain to ~/.gemini/config/mcp_config.json)
agy mcp add brain -- "$(which brain)" mcp --harness antigravity
```

> **Note:** Connecting the MCP server gives an agent access to `brain`'s tools, but does not by itself force the model to call them. Add a short instruction block to `~/.codex/AGENTS.md` or `~/.gemini/GEMINI.md` (or use lifecycle hooks where supported) so agents recall and checkpoint automatically. See the [Codex guide](docs/integrations/codex.md), [Antigravity guide](docs/integrations/antigravity.md), and [Onboarding guide](docs/guides/onboarding.md).

### Try your first memory and checkpoint

```bash
brain remember --kind decision \
  --title "Local-first storage" \
  "Use bundled SQLite with WAL mode and FTS5 so memory works offline."

brain recall "Why SQLite?"

brain checkpoint \
  --objective "Migrate pricing module to integer basis points" \
  --completed "Chose i64 prc_bp and rejected rust_decimal" \
  --remaining "Implement half_to_even_div_bps()" \
  --next-action "Define divisor and overflow contract"

brain context --task "Continue pricing migration" --budget 1500
```

## What a cross-agent handoff actually looks like

From a live macOS Apple Silicon test switching between `codex-cli 0.170.0` and `agy 1.5.12` (Antigravity) in the same Git repository, with **zero** mention of `brain` in either prompt:

**Session 1 — Codex**
1. Inspects `src/pricing.rs` and calls `brain_context` automatically.
2. Stores the architectural decision (`i64 prc_bp` with half-to-even banker's rounding) and the rejected approach (`rust_decimal` caused a 3.8x p99 latency regression in the hot loop) via `brain_remember`.
3. Saves a task checkpoint (`brain_checkpoint`) and handoff (`brain_handoff`) with the next step (`half_to_even_div_bps()`), then exits.

**Session 2 — Antigravity**
1. Opens in the same repo with a plain prompt (*"I'm picking up the pricing refactor in `src/pricing.rs`. What was already established?"*).
2. Calls `brain_context` automatically.
3. Recovers what was decided, why it was decided, what didn't work, and what remains to be done — without anyone copying a transcript or writing a handoff prompt.

*(Want to record a terminal demo GIF of your own workflow? `asciinema rec demo.cast` + `agg demo.cast demo.gif` works great for sanitized captures.)*

## Integrations

| Agent | MCP | Automatic memory | Status | Guide |
|---|---|---|---|---|
| **Codex** | Supported | Instruction-based (`AGENTS.md`) | **Live verified** (macOS arm64) | [codex.md](docs/integrations/codex.md) |
| **Antigravity** | Supported | Instruction-based (`GEMINI.md`) | **Live verified** (macOS arm64) | [antigravity.md](docs/integrations/antigravity.md) |
| **Claude Code** | Supported | `SessionStart` / `Stop` hooks | Live testing pending | [claude-code.md](docs/integrations/claude-code.md) |
| **OpenCode** | Config supported | Planned | Protocol-level | [cursor-opencode.md](docs/integrations/cursor-opencode.md) |
| **Cursor** | Config supported | Planned | Protocol-level | [cursor-opencode.md](docs/integrations/cursor-opencode.md) |
| **Grok Build** | Config supported | Pending | Experimental | [grok-build.md](docs/integrations/grok-build.md) |
| **T3 Code** | Proposed adapter | Planned | Looking for contributors | [t3code.md](docs/integrations/t3code.md) |

> Don't see your favorite agent? Adding or live-testing an integration is one of the highest-impact ways to contribute — see [Contributing an integration](docs/guides/contributing-an-integration.md).

## What you get

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>Pick up where you left off</strong><br>
      Task checkpoints and handoffs survive session resets and harness switches, so the next agent knows what is done and what is next.
    </td>
    <td width="50%" valign="top">
      <strong>Remember the stuff that matters</strong><br>
      Typed memories for decisions, negative knowledge (failed attempts), procedures, preferences, and constraints — not bloated chat dumps.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>Keep your projects separate</strong><br>
      Git-aware scopes isolate repository, branch, and worktree memory automatically so unrelated projects do not bleed into retrieval.
    </td>
    <td width="50%" valign="top">
      <strong>Follow the evidence</strong><br>
      Compact summaries link back to recorded L2 events, and <code>brain blame &lt;file&gt;</code> joins Git history with past decisions and failures.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>Keep it local</strong><br>
      Single embedded SQLite database (WAL + FTS5), offline by default, zero telemetry, and no mandatory LLM or embedding service.
    </td>
    <td width="50%" valign="top">
      <strong>Bring your own agent</strong><br>
      Talk to <code>brain</code> over stdio MCP (18 tools), CLI, local Unix socket daemon, or Rust / Python / TypeScript SDKs.
    </td>
  </tr>
</table>

Also included in the CLI for day-to-day hacking: `brain wrap -- <cmd>` (auto-captures failing builds/tests as negative knowledge and clears them when they pass), `brain stale` + `brain hooks install` (flags memories when referenced files change), `brain team push|pull` (optional Git-tracked `.brain/team.jsonl` sync), `brain replay` (closed-loop consolidation), and `brain ui` (local `127.0.0.1` inspector).

## How it works

### Three-tier memory hierarchy

Not everything belongs in a summary. `brain` keeps compact, useful context close at hand while letting agents dig into underlying recorded events when they need exact details (inspired by [*The bitter lesson for agent memory*](https://hatchery.build/blog/the-bitter-lesson-for-agent-memory); see [docs/architecture/bitter-lesson-hierarchy.md](docs/architecture/bitter-lesson-hierarchy.md)).

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/memory-hierarchy-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/memory-hierarchy-light.svg">
    <img alt="Three-tier memory hierarchy: L0 hot cache, L1 high-scent index, L2 recorded event log" src="docs/assets/memory-hierarchy-light.svg" width="760">
  </picture>
</div>

Note: L2 stores normalized recorded events that were explicitly ingested (via tools, hooks, or `brain wrap`) — `brain` does not automatically capture full raw chat transcripts.

### Git-aware scopes

```text
Your brain
├── Global preferences
├── Project A (derived from Git repo identity)
│   ├── main branch
│   └── experimental worktree
└── Project B
    └── independent project memory
```

Scope predicates are enforced in SQL before ranking and re-checked in Rust. This is an application-level isolation boundary for retrieval — not an operating-system sandbox between processes running under the same OS user.

<details>
<summary><strong>Technical workspace architecture (crates &amp; boundaries)</strong></summary>
<br>
<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/architecture-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/architecture-light.svg">
    <img alt="brain Rust workspace architecture" src="docs/assets/architecture-light.svg" width="800">
  </picture>
</div>

See [docs/architecture/overview.md](docs/architecture/overview.md) and [docs/adr/](docs/adr/) for the full design and architectural decision records.
</details>

## Benchmarks

`brainbench` is a deterministic offline evaluation and latency suite measuring retrieval correctness, scope isolation, temporal supersession, and SQLite latency. It evaluates storage and retrieval behavior — not live LLM downstream task accuracy.

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/benchmarks-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/benchmarks-light.svg">
    <img alt="BrainBench p95 search and context assembly latency" src="docs/assets/benchmarks-light.svg" width="720">
  </picture>
</div>

Recorded on Linux `x86_64` (8 vCPUs, `rustc 1.100.1`, release build) — **9/9 scenarios passing**, **0 scope violations**, **0 stale memory exposures**:

| Dataset size | DB size | Insert / item | Search p50 | Search p95 | Search p99 | Context p95 |
|---:|---:|---:|---:|---:|---:|---:|
| 100 memories | 312 KiB | 0.33 ms | 0.20 ms | 0.37 ms | 4.74 ms | 1.88 ms |
| 1,000 memories | 1.60 MiB | 0.18 ms | 0.63 ms | 0.74 ms | 0.99 ms | 4.63 ms |
| 10,000 memories | 14.8 MiB | 0.22 ms | 7.16 ms | 7.66 ms | 8.37 ms | 30.76 ms |

Reproduce on your own machine (add `--large` for 50k or `--scale-100k` for 100k):

```bash
cargo run --release --bin brainbench
```

## Your memory belongs to you

- **Local by default:** Everything lives in a single SQLite file on your machine (`~/Library/Application Support/ai.brain.brain/brain.db` on macOS, `~/.local/share/brain/brain.db` on Linux).
- **No cloud, no telemetry, no mandatory API keys:** `brain` makes zero outbound network calls by default.
- **Defense-in-depth:** Deterministic pre-persistence redaction strips common API keys, private keys, JWTs, bearer tokens, and credentialed URLs; retrieved context is framed in `<brain_memory_data trust="untrusted">`; agent-written L2 SQL runs in an ephemeral scope-filtered in-memory sandbox with SQLite authorizer, resource limits, and timeouts.
- **Honest boundaries:** Pattern-based redaction cannot catch every novel secret format, same-user OS processes share filesystem access, and SQLite deletion cannot guarantee physical disk erasure across WAL frames, OS caches, or SSD wear leveling.

See [SECURITY.md](SECURITY.md) and [docs/security/threat-model.md](docs/security/threat-model.md) for the full threat model and deletion semantics.

## Roadmap

*These aren't all promises. They're directions worth exploring.*

- **What works today:** Local persistent memory, cross-session retrieval, checkpoints & handoffs, Git-aware scopes, L0/L1/L2 event-backed hierarchy, devtool CLI (`blame`, `wrap`, `stale`, `team`, `replay`, `ui`), and live-verified Codex + Antigravity integration.
- **What's next:** More live-verified agent harnesses, lower-friction automatic memory capture, optional learned local embeddings, prebuilt release binaries, and stronger real-world evaluation.
- **Things we'd love help with:** T3 Code adapter, OpenCode plugin, live Claude Code & Cursor testing, Windows workflow polish, local embedding backends, and realistic multi-session benchmarks.

## Contributing

`brain` started because switching between AI coding agents was annoying. If you've run into the same problem, I'd love for you to help shape it.

You don't need to be a Rust systems veteran to contribute. High-value ways to jump in:
- Integrating or live-testing a coding agent ([integration guide](docs/guides/contributing-an-integration.md))
- Reporting a rough edge or bug ([open a bug report](.github/ISSUE_TEMPLATE/bug_report.yml))
- Improving docs, examples, or installation ergonomics
- Writing security regression tests or retrieval benchmarks

### Contributor quickstart

```bash
# Fork on GitHub, then clone your fork
git clone https://github.com/<your-username>/brain.git
cd brain

git checkout -b my-change
cargo build
cargo test --workspace
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
```

Open a PR with a short note on what changed, why, and how you tested it. Issue filters: [good first issues](https://github.com/arpjw/brain/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) · [help wanted](https://github.com/arpjw/brain/issues?q=is%3Aissue+is%3Aopen+label%3A%22help+wanted%22) · [integrations](https://github.com/arpjw/brain/issues?q=is%3Aissue+is%3Aopen+label%3Aintegration) · [bugs](https://github.com/arpjw/brain/issues?q=is%3Aissue+is%3Aopen+label%3Abug). *(Maintainer note: create these standard labels when opening the repo publicly.)*

See [CONTRIBUTING.md](CONTRIBUTING.md) and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for the full guide.

---

`brain` is still young. There are probably rough edges, things we haven't thought of, and better ways to do some of this.

If you're experimenting with agents, building your own harness, or just tired of repeating yourself across sessions, we'd love to see what you do with it. Open an issue, send a PR, or tell us what broke.

Licensed under the [Apache License, Version 2.0](LICENSE).
