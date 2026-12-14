# Grok Build Integration

**Status:** Standard MCP stdio configuration implemented (`brain connect grok-build`); live Grok Build client verification pending.

## Setup

Generate the configuration snippet safely (dry-run by default):

```bash
brain connect grok-build
```

Place the generated `mcpServers.brain` entry in your Grok Build MCP configuration (e.g., `.grok/mcp.json`):

```json
{
  "mcpServers": {
    "brain": {
      "command": "brain",
      "args": ["mcp", "--harness", "grok-build"]
    }
  }
}
```
