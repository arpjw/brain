# ADR 0004: Pre-Persistence Deterministic Secret Redaction and Untrusted-Data Framing

- **Status:** Accepted
- **Date:** 2026-12-13

## Context

Agents may inadvertently pass API keys, private keys, or credentialed URLs into memory writes, and untrusted repositories may attempt prompt injection via persisted memories.

## Decision

1. Run deterministic regex-based secret redaction in `brain-core::redaction` before every persistence path (`remember`, `revise`, `checkpoint`, `ingest`, `import`), replacing matched tokens with typed placeholders (e.g., `[REDACTED:OPENAI_KEY]`) and recording redaction metadata.
2. Run non-blocking heuristic prompt-injection indicator scanning (`suspicious_flags`) on persisted content and wrap all assembled context packages in explicit untrusted-data boundaries (`<brain_memory_data trust="untrusted">`).

## Consequences

- **Positive:** Prevents accidental persistence of common credential formats without external dependencies; makes retrieved memory unambiguously distinguishable from system/user instructions.
- **Negative:** Regex redaction has known blind spots for custom/unstructured secrets; heuristic injection flags can have false positives/negatives and are therefore advisory only.
