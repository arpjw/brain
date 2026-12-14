# Contributing an Agent Integration

Adding or live-testing support for another coding agent is one of the best ways to help `brain` grow. You don't need to understand the entire Rust storage engine—most integrations live in a few small files.

## Integration architecture

`brain` connects to agent harnesses through three layers, from simplest to deepest:

1. **MCP registration (`brain mcp --harness <name>`)** — standard stdio JSON-RPC 2.0 server exposing 18 memory, checkpoint, handoff, and L0/L1/L2 event-log tools (`crates/brain-mcp/`).
2. **Automatic invocation** — either native harness lifecycle hooks (`SessionStart` / `Stop` -> `brain ingest`) or a concise global/repo instruction snippet (`AGENTS.md`, `GEMINI.md`, etc.) telling the agent when to call `brain_context`, `brain_remember`, and `brain_checkpoint`.
3. **Config generation & cleanup (`brain connect` / `brain disconnect`)** — non-destructive config merge and removal in `crates/brain-cli/src/integrations.rs`.

## Relevant source files

| File | What lives there |
|---|---|
| `crates/brain-cli/src/integrations.rs` | Compatibility matrix, `generate_config_snippet`, non-destructive JSON/TOML `write_config_file`, and `disconnect_json_config` |
| `crates/brain-cli/src/main.rs` | `brain connect`, `brain disconnect`, `brain ingest`, and `brain mcp` CLI entrypoints |
| `crates/brain-mcp/src/server.rs` | Stdio JSON-RPC 2.0 MCP server and tool handlers |
| `docs/integrations/<harness>.md` | Setup, automatic invocation, verified behavior, and known limitations |

## Safety rules for configuration helpers

- **Never overwrite unrelated user settings:** parse existing JSON or TOML files and merge/remove only the `brain` entry.
- **Create a backup first:** write `<target>.brain.bak` before mutating an existing file.
- **Dry-run by default:** `brain connect <harness>` prints the snippet unless `--output <path>` is explicitly passed.
- **Prefer absolute executable paths** when documenting CLI registration (`"$(which brain)"`), because GUI apps and non-login shells often omit `~/.cargo/bin` from `PATH`.
- **Never read private transcripts or store secrets:** lifecycle hooks should ingest only compact normalized metadata.

## Testing cross-agent continuity

To qualify an integration as **Live verified**, test it in an isolated temporary Git repository alongside another live harness (e.g., Codex or Antigravity):

1. Start Agent A in the temp repo and store a decision, a failed approach (`negative`), and a checkpoint—ideally without mentioning `brain` in the prompt if testing automatic invocation.
2. Exit Agent A completely.
3. Start Agent B in the same repo with a plain continuation prompt and verify it recovers the decision, rejected approach, and checkpoint.
4. Open a second unrelated Git repo and verify zero memories leak across repositories.

## Integration contribution checklist

- [ ] Official harness MCP or extension API was checked and linked in `docs/integrations/<harness>.md`.
- [ ] `brain connect <harness>` / `brain disconnect` preserves existing user config entries and creates `.brain.bak`.
- [ ] Memory write (`brain_remember`) and retrieval (`brain_context` / `brain_recall`) work end-to-end.
- [ ] Repository scope is detected accurately from Git.
- [ ] Automatic invocation behavior (hooks vs. instructions vs. manual) is documented honestly.
- [ ] Cross-agent transfer was tested and recorded with exact harness version and OS/arch.
- [ ] Unsupported capabilities and limitations are explicitly stated.
