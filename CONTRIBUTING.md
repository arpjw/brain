# Contributing to `brain`

Thanks for checking out `brain`. This project started because switching between AI coding agents was annoying, and it gets better every time someone tests a new harness, finds an edge case, or simplifies the workflow.

You don't need to know the entire codebase before opening a PR. Small, focused contributions are the best kind.

## Getting started

**Requirements:** a recent Rust toolchain (`rustc` / `cargo`, Rust 2024 edition) and `git`.

```bash
git clone https://github.com/<your-username>/brain.git
cd brain

# Build and run the full test suite
cargo build
cargo test --workspace

# Format and lint (CI enforces both)
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings

# Try the CLI locally
cargo run --bin brain -- init
cargo run --bin brain -- doctor

# Try the stdio MCP server locally
cargo run --bin brain -- mcp --harness codex
```

## Finding something to work on

- **Agent integrations:** live-testing Claude Code, Cursor, OpenCode, Grok Build, or building a T3 Code adapter. See [docs/guides/contributing-an-integration.md](docs/guides/contributing-an-integration.md).
- **Good first issues & help wanted:** check the issue tracker for scoped bugs, DX rough edges, and docs improvements.
- **Security & reliability tests:** adversarial SQL sandbox tests, Git worktree/submodule edge cases, and deletion/redaction checks.
- **Benchmarks & evaluation:** realistic multi-session retrieval scenarios in `benchmarks/brainbench/`.

## Contribution workflow

1. Fork the repository and create a focused branch (`git checkout -b fix/short-description`).
2. Keep changes small and coherent. Add tests for bug fixes or behavior changes.
3. Run the checks that apply (`cargo test --workspace`, `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`).
4. Open a pull request explaining **what** changed, **why**, and **how** you verified it.

For larger architectural changes, opening a quick issue first helps avoid wasted effort—not as a gatekeeper, just to align early.

## Architectural principles

When modifying the runtime, keep these invariants intact:

- **Local-first & offline by default:** no telemetry, no hidden network calls, no mandatory inference or embedding provider.
- **Harness independence:** `brain-core` and `brain-store` stay decoupled from any specific coding agent or model vendor.
- **Typed, evidence-backed memory:** memories carry explicit kinds, statuses, provenance, and repository-relative evidence.
- **Hard scope isolation:** retrieval filters by authorized scope in SQL before ranking and re-checks in Rust.
- **Data compatibility:** schema changes must use versioned migrations in `crates/brain-store/src/migrations.rs` so existing local databases upgrade cleanly.

## What maintainers value

- Small, readable pull requests.
- Reproducible bug reports (without private databases or credentials).
- Honest benchmark and integration reports—clearly stating what was live-tested vs. simulated.
- Clear, concise documentation.

## AI-assisted contributions

`brain` is an AI developer tool, so AI-assisted PRs are welcome. You remain responsible for understanding, testing, and standing behind every line you submit—please don't open large unverified agent-generated dumps. Mentioning how you tested or generated a change is appreciated whenever it helps reviewers reproduce results.

## Security issues

If you find a vulnerability involving private memory leakage, scope bypass, secret handling, SQL sandbox escape, or destructive file operations, please follow [SECURITY.md](SECURITY.md) instead of opening a public issue.

## Code of Conduct

Please read and follow our [Code of Conduct](CODE_OF_CONDUCT.md).
