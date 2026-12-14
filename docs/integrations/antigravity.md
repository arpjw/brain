# Antigravity Integration

**Status:** Standard MCP stdio configuration implemented (`brain connect antigravity`); live Antigravity client verification pending.

## Setup

Generate the configuration snippet safely (dry-run by default):

```bash
brain connect antigravity
```

Place the generated `mcpServers.brain` entry in your Antigravity MCP configuration (e.g., `.antigravity/mcp.json`):

```json
{
  "mcpServers": {
    "brain": {
      "command": "brain",
      "args": ["mcp", "--harness", "antigravity"]
    }
  }
}
```
