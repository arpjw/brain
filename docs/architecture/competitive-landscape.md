# Competitive Landscape

Concise assessment of existing agent memory approaches as of 2026:

| Project / Category | Strengths | Limitations relative to `brain` |
|---|---|---|
| **Mem0** | Broad Python/JS ecosystem, hosted & self-hosted graph/vector memory, automatic LLM extraction. | Python/hosted-centric; typically requires external LLM + vector store (Qdrant/etc.) for core extraction and retrieval. |
| **Letta (MemGPT)** | Mature stateful agent runtime with tiered self-editing memory and archival storage. | Full agent runtime/server rather than a lightweight, harness-agnostic memory substrate for existing coding agents. |
| **Zep** | Strong temporal knowledge graph (Graphiti) for conversational & enterprise memory. | Server/graph-DB oriented; heavier operational footprint than a zero-daemon local SQLite binary. |
| **Beads** | Git-native issue/task tracking for coding agents; lightweight and repo-local. | Focused on task/issue tracking in Git rather than cross-repo, provenance-tracked epistemic memory + MCP context assembly. |
| **Generic MCP memory servers** | Simple JSON/SQLite key-value or entity-graph servers easy to wire into MCP hosts. | Usually lack Git-aware scope isolation, epistemic status/supersession, secret redaction, conflict tracking, and budgeted handoff assembly. |
| **Static `AGENTS.md` / `.cursorrules`** | Zero runtime overhead, version-controlled, universally understood. | Static, manually maintained, lacks episodic/negative knowledge, checkpoints, temporal supersession, and cross-session continuity. |

## `brain`'s differentiation

- Single native Rust binary (`#![forbid(unsafe_code)]`), zero runtime dependencies (bundled SQLite + FTS5).
- Local-first and offline by default — no mandatory LLM, embeddings, Docker, or cloud account.
- Git-aware hierarchical scope isolation enforced before ranking.
- Structured epistemic ontology (decisions, negative knowledge, provenance, revisions, explicit conflicts).
- First-class cross-agent checkpoints and handoffs via universal MCP + CLI + lifecycle hooks.
- Reproducible, deterministic evaluation suite (`brainbench`).
