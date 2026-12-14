# Onboarding Guide: Using `brain` Across Your Engineering Projects

Once `brain` is installed and registered globally with Codex and Antigravity, **no per-repo setup is required** to get isolated, cross-agent memory. `brain` derives repository and branch/worktree scopes automatically from Git.

## 1. Verify Your Local Setup (One-Time)

```bash
~/.cargo/bin/brain doctor
codex mcp get brain
agy mcp list
```

- Database location on macOS: `~/Library/Application Support/ai.brain.brain/brain.db`
- Both Codex and Antigravity point to the same SQLite database via `/Users/<you>/.cargo/bin/brain mcp` and share memories automatically within the same Git repository while staying strictly isolated from other repositories.

## 2. Daily Workflow Across Codex & Antigravity

Because `~/.codex/AGENTS.md` and `~/.gemini/GEMINI.md` both instruct your agents to use `brain`:
1. **Start work in Codex (or Antigravity)** in any Git repo — the agent calls `brain_context` automatically to load active checkpoints, decisions, and known dead ends.
2. **Switch harnesses mid-task** — open the same repo in Antigravity (or Codex) and simply say *"continue the refactor"* without writing a handoff summary. The new agent retrieves the checkpoint, architectural decisions, and failed approaches automatically.
3. **Never worry about cross-repo leakage** — switching to another repo switches the authorized Git `repository_id` scope automatically.

## 3. High-Leverage CLI Commands in Any Repo

```bash
# Inspect what your next agent turn will receive
brain context --task "current objective" --budget 1500

# See why a file exists (decisions, failed attempts, L2 events, git log)
brain blame src/main.rs

# Auto-capture failing test/build commands as Negative knowledge + recovery when they pass
brain wrap -- cargo test

# Check for memories whose referenced files changed since they were recorded
brain stale --mark-disputed

# Optionally install non-destructive post-commit / post-checkout hooks in a repo
brain hooks install

# Launch local read/resolve web inspector (127.0.0.1 only)
brain ui --port 7878

# Optional Git-tracked team sync (.brain/team.jsonl) for shareable repo decisions
brain team push
brain team pull
```

## 4. Rollback / Cleanup

- Backups of your original configs are saved as `*.brain.bak` (`~/.codex/config.toml.brain.bak`, `~/.codex/AGENTS.md.brain.bak`, `~/.gemini/config/mcp_config.json.brain.bak`).
- To disable `brain` in either harness at any time:
  ```bash
  codex mcp remove brain
  agy mcp remove brain
  ```
