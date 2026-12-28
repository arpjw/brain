# Cursor and OpenCode

## Cursor
- **Status:** MCP stdio configuration verified (`brain connect cursor`).
- Place the generated JSON into `.cursor/mcp.json` to expose all `brain_*` tools.
- Automatic lifecycle hooks are not yet implemented; pair with `.cursor/rules/` pointing at `brain_context` and `brain_checkpoint`.

## OpenCode
- **Status:** MCP stdio configuration verified (`brain connect opencode`).
- Place the generated `mcp.brain` local entry into `opencode.json`.

## Other harnesses

See the [Codex](codex.md), [Antigravity](antigravity.md), [Claude Code](claude-code.md) and [Grok Build](grok-build.md) guides. Any harness supporting standard MCP stdio (`2024-11-05` or `2025-03-26`) can use `brain mcp --harness <name>`.
