# Project status

The 0.1.x line is an early source release, centered on the local Rust CLI and MCP runtime.

| Component | Status |
| --- | --- |
| SQLite persistence, Git scopes, typed retrieval, checkpoints, L0/L1/L2 | Implemented; covered by workspace tests |
| Codex and Antigravity | Live verified on macOS arm64 |
| Claude Code, Cursor, OpenCode, Grok Build | Integration configuration available; see each guide for verification limits |
| T3 Code | Adapter proposal; `brain connect t3code` prints a draft manifest that T3 Code does not read yet |
| Local web inspector and Unix daemon | Implemented (daemon is Unix-only) |
| Rust SDK | Implemented |
| Python and TypeScript clients | Source previews, not registry releases |

Release candidates run the workspace tests, dependency advisory/license checks and packaging smoke tests. Refer to [Actions](https://github.com/arpjw/brain/actions) for current results; the deterministic [BrainBench results](../benchmarks/results/) are not downstream LLM evaluations.

Before changing the storage schema, authorization model or MCP protocol, read the [ADRs](adr/) and [threat model](security/threat-model.md).
