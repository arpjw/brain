# Article evaluation

- `METHODOLOGY.md`: commands, fixtures, timing definitions, sample sizes and pilot design.
- `LIMITATIONS.md`: observed lifecycle limits and scientific boundaries.
- `run.py`: original baseline, seeded scale runs, independent process workloads and lock timeout.
- `process_checks.py`: MCP handoff, forced exit, revision race and linked-worktree checks.
- `live_probe.py`: explicitly authorized real-harness feasibility pilot.
- `summarize.py`: chart-ready aggregate metrics from retained observations.
- `../brainbench/src/bin/article_eval.rs`: isolated Rust benchmark executable.

Results are in `../results/article-20261224T231309Z/` (primary offline repeat),
`../results/article-20261224T225742Z/` (exploratory overlapping-load run), and
`../results/live-pilot-20261224/` (four live feasibility trials).

Only each run's `SUMMARY.md` is committed. The raw samples (about 6 MB per run) stay local and
can be regenerated with the scripts.

All test memory databases are created in temporary directories. Never point these
scripts at a personal memory database. No production runtime code was changed.
Historical `v0.1.0-macos-arm64.json` remains intact.
