# T3 Code Sidecar Adapter

**Status:** Sidecar manifest and CLI/MCP bridge implemented (`brain connect t3code`); no upstream fork required.

## Sidecar Manifest

```bash
brain connect t3code
```

Outputs a sidecar manifest pairing `brain mcp --harness t3code` with explicit session-start context assembly (`brain context --json --budget 1500`) and session-end normalized event ingestion (`brain ingest --format normalized`).
