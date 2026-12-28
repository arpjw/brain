# Primary offline results

Follow-up run after compilation and live pilots completed. Ordinary host conditions remain uncontrolled. Audited production commit: `34aad1fc56072e4d809c314a918caedb39713df4`. New harness SHA-256: `2fd0fce58ed3ba25faff8d5ed7c794b82505dc619161c8cc85b1d99c15a41602`. Apple M3, 8 GiB RAM, macOS 27.0, Rust 1.94.1, release build, 24 December 2026 UTC.

| Records | MiB | Search p50 ms | Search p95 ms | Search p99 ms | Context p95 ms | Inserts/s |
|---:|---:|---:|---:|---:|---:|---:|
| 100 | 0.37 | 0.29 | 0.32 | 0.35 | 0.68 | 4299 |
| 1,000 | 1.83 | 0.70 | 0.75 | 0.78 | 1.53 | 4851 |
| 10,000 | 16.24 | 5.82 | 6.14 | 6.87 | 12.42 | 4221 |
| 50,000 | 80.45 | 28.30 | 29.71 | 30.59 | 57.63 | 3829 |
| 100,000 | 161.04 | 55.95 | 57.91 | 63.44 | 114.90 | 3655 |

Cells are medians of per-run statistics, three seeds each. 160 warm searches and 40 context calls/run. Original baseline: 9/9 scenarios passed, zero detected scope or stale exposures in that fixture. Expanded probes found one past-deadline hit before sweep and none after, and confirmed that evidence ingestion alone leaves a cache entry current.

All twelve concurrent bursts passed with zero API failures or row-count mismatches and healthy SQLite/FTS diagnostics. Deliberately holding a write lock caused one failed insert after 5.20 seconds. Both normal-exit and forced-exit MCP handoffs recovered all five elements. Two revision races each admitted one update and rejected one. Repository-level worktree sharing passed with no sibling-branch leaks in the tested cases.

All four retrieval modes scored Recall@5 0.167, Precision@5 0.067 and MRR 0.333 on six queries, with five timing repeats. This is weak retrieval performance and no observed hybrid/link gain on this fixture. Live pilot: both conditions passed 10/10 checks in same-harness and cross-harness pairings. No correctness advantage, token-saving claim or general efficacy claim is supported.

The earlier overlapping-load run is retained in article-20261224T225742Z. At 100k its median per-run p95/p99 was 101.21/319.15ms versus 57.91/63.44ms here. This demonstrates environmental sensitivity; it does not isolate a causal hardware or SQLite effect. No historical artifacts or production code were modified.
