# Results summary

Audited commit: `34aad1fc56072e4d809c314a918caedb39713df4`. Apple M3, 8 GiB RAM, macOS 27.0 (26A428), Rust 1.94.1, release build, 24 December 2026 UTC.

Original suite: 9/9 passed; zero detected scope violations or stale exposures in that fixture. Expanded lifecycle probes revealed deadline-before-sweep and explicit-cache-invalidation limits. Do not generalize the baseline zero counts to all stale-memory behavior.

| Records | Checkpointed MiB | Search p50 ms | Search p95 ms | Context p95 ms | Inserts/s |
|---:|---:|---:|---:|---:|---:|
| 100 | 0.37 | 0.28 | 0.30 | 0.57 | 4161 |
| 1,000 | 1.83 | 0.70 | 0.75 | 1.50 | 4797 |
| 10,000 | 16.24 | 5.83 | 7.08 | 12.95 | 4043 |
| 50,000 | 80.45 | 28.30 | 29.02 | 60.81 | 3406 |
| 100,000 | 161.04 | 58.72 | 101.21 | 265.98 | 3313 |

Cells are medians of three per-run statistics. Warm in-process calls, 160 searches and 40 contexts/run, 8 search warmups. Reopened connections retain OS cache. See raw JSON for all observations and resources. At 100k, whole-process peak RSS ranged 15.2–17.5 MiB. Ordinary background activity makes tail timings descriptive rather than hardware-isolated.

Twelve concurrent burst trials (400 operations/process) completed without API errors or row-count mismatches; SQLite/FTS diagnostics passed. A deliberately held write lock produced one failed insert after 5.20s. Independent MCP tests recovered constraint, decision, negative knowledge, checkpoint and evidence after normal and forced termination; each two-process revision race admitted exactly one writer. Cross-worktree repository sharing passed with zero sibling-branch leaks in those cases.

All four retrieval variants achieved Recall@5 0.167, Precision@5 0.067 and MRR 0.333 on six labeled queries. Five repeats are timing repetitions, not additional independent questions. This is a weak retrieval result and no observed quality gain from hybrid/link expansion on this corpus.

Historical timings are retained in the original artifact. The current baseline is slower than those historical values, but compiler, dependencies, machine conditions and measurement dates differ; causality is not established.

Live-pilot results are recorded separately, with ordinary WORKLOG.md continuity available to controls. No general downstream task-performance claim is justified.
