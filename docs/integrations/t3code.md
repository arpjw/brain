# T3 Code Integration (Architecture Proposal)

**Status:** Planned (not yet implemented as an upstream adapter).

## Why T3 Code is a strategic integration target

Because multi-agent orchestrators like T3 Code coordinate multiple underlying coding agents (e.g., Codex and Claude Code) on the same repository and worktrees, `brain` can serve as a shared local memory substrate across all managed threads.

## Proposed integration surfaces

1. **Shared MCP server registration:** T3 Code passes the same `brain mcp --data-dir <path>` configuration to every spawned agent thread, scoped to the active worktree/branch.
2. **Thread lifecycle event consumer:** T3 Code emits normalized events (`session.started`, `task.updated`, `checkpoint.created`, `handoff.created`) to `brain ingest --format normalized`.
3. **Cross-agent handoff backend:** When a user switches a thread from one provider/harness to another, T3 Code queries `brain context --budget 4000` to inject structured decisions, negative knowledge, and the active checkpoint without forwarding full transcripts.

`brain connect t3code` prints a draft sidecar manifest for this design. T3 Code does not read it yet, and no upstream pull request or fork has been created.
