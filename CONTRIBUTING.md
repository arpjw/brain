# Contributing to brain

## Prerequisites

- Stable Rust toolchain (`rustup`, `rustfmt`, `clippy`)
- Git (for Git-aware project identity tests)

No external database, Docker, Python, or API keys are required.

## Workflow

1. Create a focused branch from `main`.
2. Make minimal, well-tested changes following the crate dependency hierarchy in `AGENTS.md`.
3. Run verification before committing:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

4. Update `docs/STATUS.md` and add an ADR in `docs/adr/` for consequential architectural decisions.
5. Keep commits small, coherent, and free of real credentials or unrelated files.
