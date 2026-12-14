# Security Policy

## Scope

`brain` persists engineering context, architectural decisions, and task checkpoints locally. Because persistent memory can influence future AI agent sessions, security and privacy are core architectural requirements.

See [docs/security/threat-model.md](docs/security/threat-model.md) for the formal threat model, trust boundaries, and known limitations.

## Security guarantees and boundaries

- **Local-first by default:** No telemetry, analytics, outbound network requests, or remote sync.
- **Hard scope isolation:** Queries explicitly specify their authorized scope; repository and branch boundaries are enforced before retrieval ranking.
- **Secret redaction:** Deterministic pattern-based redaction runs before persistence for common credential formats (API keys, private keys, JWTs, bearer tokens, credentialed URLs). Automated redaction is defense-in-depth and cannot guarantee catching every secret format.
- **Untrusted-data framing:** Retrieved memories and checkpoints are explicitly delimited as untrusted data, not privileged instructions. `brain` never executes remembered commands or grants permissions.
- **OS-level boundary:** `brain` cannot isolate mutually malicious processes running under the same unrestricted OS user account.
- **SQLite deletion limits:** Logical deletion (`retracted`) preserves auditability; physical deletion (`--purge`) removes rows and FTS5 entries and runs `VACUUM` when requested, but cannot guarantee physical disk erasure across SQLite WAL frames, OS page caches, SSD wear leveling, or filesystem snapshots.

## Reporting a vulnerability

This repository is currently private during initial development. Report security issues directly to the repository owner (`arpjw`) rather than opening public disclosures. Include reproduction steps and affected crate/command details.
