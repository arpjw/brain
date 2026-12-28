# Brain article evaluation protocol

This suite evaluates current source, not a proposed architecture. All corpora and
pricing numbers are synthetic. No personal Brain database or provider transcript
is opened. Production code and historical results remain unchanged.

## Reproduce

From the repository root:

```sh
cargo test --workspace --locked > /tmp/brain-baseline-tests.log 2>&1
cargo build --release --locked --bin brainbench --bin article_eval --bin brain
python3 benchmarks/article-evaluation/run.py
python3 benchmarks/article-evaluation/process_checks.py
```

`run.py` creates a unique UTC-stamped results directory; it never overwrites a
prior run. It uses Python standard-library orchestration and the real Rust store
and retrieval interfaces. macOS `/usr/bin/time -l`, `sysctl`, and `sw_vers` are
required for this environment recorder. Rust fixtures themselves are portable.
Record the process-check output in that directory. Raw per-operation timings,
fixture seeds, commit, compiler, hardware, build profile and source digest are
retained. No network is used by the benchmark binaries.

## Baseline and scaling

Run the original brainbench unchanged. Its percentile convention and corpus are
preserved, so its output is distinct from the expanded evaluation. Historical
results predate a SQLite refresh and a different compiler and are not a paired
performance regression test.

The expanded corpus uses a specified wrapping 64-bit LCG, seeds 41, 42 and 43,
eight overlapping engineering topics, five repository scopes, five memory kinds,
three importance levels and active/disputed/retracted/expired states. Every
record includes a unique ordinal. This is controlled synthetic coverage, not a
sample of real usage. Equal project weights may differ materially from a user's
working set. Search uses OR-term FTS; unrelated topics deliberately share terms.

Each scale is independently constructed three times: 100, 1,000, 10,000, 50,000,
100,000 records. Each insert includes public API validation, redaction, indexes,
and a transaction. Ingestion throughput also includes fixture construction.
Eight lexical searches warm the connection. Then 160 timed searches and 40 timed
context calls are recorded per run; correctness checks occur after timing.
Context uses a 2,000 estimated-token budget. Returned records are checked for
scope and current status; this is not a recall guarantee. Six separately labeled
queries measure retrieval quality.

Warm latency is in-process API latency, excluding JSON, CLI startup and Git
detection. Sixteen reopened-connection searches measure the first query after
opening a connection; opening is measured separately. OS cache is deliberately
not purged: these are NOT cold-disk measurements. Database size is measured after
closing the last connection, which checkpoints the WAL. It excludes temporary
WAL/SHM peaks. `/usr/bin/time -l` reports process-wide maximum RSS including corpus
construction, not incremental query memory. Quantiles use nearest rank
`ceil(p*n)-1`; a p99 from 160 samples is descriptive, not a stable tail estimate.
The machine is an ordinary laptop, not thermally controlled or otherwise idle.
Initial pilot agent activity and compilation overlapped portions of this run.
No hardware-level latency attribution is justified.

## Independent-process concurrency

A preinitialized file-backed database and filesystem barrier start independent
Rust executables together. Each process performs 400 unthrottled operations:
1 reader/1 writer, 4/1, 4/4, and 8/2, each repeated three times. Finite workloads
can end at different times; this is a burst test, not an indefinitely sustained
steady-state service test. Latency includes lock waiting inside the API but not
process startup. Throughput includes barrier release through all process exits.
Failures retain their error text. Final row counts are reconciled with successful
unique writes, with SQLite integrity and FTS consistency checks. This does not
instrument every lock wait or WAL checkpoint.

A separate deliberate failure test holds BEGIN IMMEDIATE in an independent
Python process after the Rust writer has opened its connection. The writer's
5,000ms busy timeout must become an observable failed operation. Python's SQLite
is used only as the competing lock holder. No timeout is shortened in production.

## Lifecycle and continuity

Fixtures cover supersession, retraction, 20 revisions, explicit conflicts,
deadline behavior before and after sweep, and cache behavior before and after
explicit invalidation. One hundred unauthorized exact-match distractors challenge
an authorized weaker match. Existing property and storage tests remain part of
the baseline. Process checks use real Git branches and a linked worktree, two MCP
clients with identical expected revisions, and both EOF and SIGKILL shutdown.
SIGKILL occurs after acknowledged writes, not at every possible transaction
instruction. Evidence is inserted through the explicit normalized CLI ingestion
path. All five handoff elements are recovered through a new MCP process.
Finite zero-violation observations are not formal security guarantees.

## Retrieval quality

Six manually labeled engineering queries, two relevant records each (decision
and procedure), twelve overlapping distractors and one unauthorized exact-match
record per query. The same corpus and qrels are used for lexical, 256-dimensional
feature-hash, hybrid, and hybrid-plus-links retrieval. Five timing repetitions do
not create 30 independent queries. Report macro Recall@5, Precision@5, MRR and
latency. Returned content bytes/4 is labeled content-only token estimation; it is
not the entire prompt or a provider tokenizer measurement. Access tracking is
disabled. Links are explicitly authored in the fixture. Hash embeddings are
lexical/subword features, not learned semantic representations. This small set
is a diagnostic ablation, not an independently held-out quality benchmark.

## Live pilot

The user authorized included Antigravity subscription access. `live_probe.py`
runs synthetic planning and implementation sessions in disposable Git repos.
Both conditions can write WORKLOG.md and inspect identical initial source,
README, task instructions and Git history. Treatment additionally has an explicit
Brain CLI path and temporary data directory. The control is not forbidden from
keeping ordinary notes. Ten predefined integer-rounding checks are held out of
the resumed prompt; the planning prompt supplies the real requirements.

Fresh sessions use each harness's default model, so cross-harness results are
confounded by model/harness differences. This is a feasibility pilot, not a
powered randomized trial. Provider-reported usage is retained when exposed;
missing tool counts/tokens remain null, never inferred from response length.
Provider event streams are discarded with the temporary directory; only
synthetic task code, work logs, test counts and sanitized metrics are retained.
No actual private dogfooding anecdote is asserted. Integration guides describe
prior live verification, but do not supply independently reviewable raw evidence.

### Pilot reproduction (explicitly authorized account access only)

```sh
python3 benchmarks/article-evaluation/live_probe.py benchmarks/results/new-live-pilot control agy 0
python3 benchmarks/article-evaluation/live_probe.py benchmarks/results/new-live-pilot brain agy 0
python3 benchmarks/article-evaluation/live_probe.py benchmarks/results/new-live-pilot control codex 0
python3 benchmarks/article-evaluation/live_probe.py benchmarks/results/new-live-pilot brain codex 0
```

Requires already authenticated `agy` and `codex`; it does not provision an
account. Inspect the commands before running against any metered account.
The runner keeps ordinary WORKLOG.md in both conditions. Run identifiers must be
unique; trial artifact directories are created without overwrite permission.
The captured synthetic final files are included so the correctness checks can
be independently reviewed. Default harness models are not pinned, and fresh
sessions may still inherit harness-level defaults. This limits reproduction of
model behavior even when task source and test cases are identical.

### Repeat run

The first run (`article-20261224T225742Z`) overlapped builds and pilot activity.
The follow-up (`article-20261224T231309Z`) started after those jobs completed.
The follow-up is the primary article dataset; the first is retained as an
exploratory run, not silently replaced. The follow-up removes known deliberate
workload overlap but does not control all host processes, temperature or clocks.
Fixture contents and scopes are seed-reproducible; generated ULIDs and timestamps
vary, and recency/tie-breaking can therefore vary between runs.
