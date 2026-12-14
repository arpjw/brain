# OpenAI Codex Integration

**Status:** MCP stdio server and TOML config generation verified locally (`brain connect codex`); live Codex CLI verification pending. Automatic lifecycle hooks depend on upstream Codex support (explicit `AGENTS.md` workflow documented below).

## Level 1: MCP stdio configuration

Generate the configuration snippet safely (dry-run by default):

```bash
brain connect codex
```

Add the output to `.codex/config.toml` (project-scoped) or `~/.codex/config.toml` (user-scoped):

```toml
[mcp_servers.brain]
command = "brain"
args = ["mcp", "--harness", "codex"]
```

## Recommended `AGENTS.md` workflow

Until Codex exposes standardized session-start/session-end lifecycle hooks, add the following instruction to your repository's `AGENTS.md`:

```markdown
At the start of a task, call `brain_context` to inspect active checkpoints, prior architectural decisions, and negative findings.
Before ending a session or switching agents, call `brain_remember` for durable decisions/failed attempts and `brain_checkpoint` with completed/remaining steps.
```

## Limitations

- Configuring an MCP server does not guarantee automatic tool invocation by the model without explicit instructions.
- `brain` never reads private Codex session transcripts.
