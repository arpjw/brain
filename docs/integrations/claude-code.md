# Claude Code Integration

**Status:** MCP stdio configuration verified (`brain connect claude-code`); `SessionStart` and `Stop` lifecycle hooks implemented via `brain context` and `brain ingest --format claude-hook`.

## Level 1: Project MCP registration (`.mcp.json`)

```json
{
  "mcpServers": {
    "brain": {
      "command": "brain",
      "args": ["mcp", "--harness", "claude-code"]
    }
  }
}
```

## Level 2: Lifecycle hooks (`.claude/settings.json`)

```json
{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "brain context --budget 2000"
          }
        ]
      }
    ],
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "brain ingest --format claude-hook"
          }
        ]
      }
    ]
  }
}
```

## Privacy & limitations

- `brain ingest --format claude-hook` strips raw transcript paths and verbose tool output; only compact normalized metadata (`hook_event_name`, `tool_name`, `session_ref`) is stored with idempotency keys.
- Hook payload shapes may evolve across Claude Code versions; unknown fields are safely ignored.
