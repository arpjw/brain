# Limitations and findings requiring follow-up

## Observed behavior at commit `34aad1f`

Two of these have since been fixed on `main`: passed `valid_until` deadlines now hide a memory
without a sweep, and kind, tag, status and time filters now apply before the candidate cap.

- A past `valid_until` is returned until `sweep_expired` marks it Expired.
  Retrieval filters status, not deadlines. The fixture records one before-sweep
  hit and zero after-sweep hits. Do not promise automatic deadline enforcement.
- Cache entries survive newly ingested evidence until explicitly invalidated.
  Source-event sequences carry provenance; they do not implement an automatic
  dependency tracking system.
- Lexical FTS retrieves a capped candidate set before kind/tag/time post-filters.
  An eligible lower-ranked record can be missed. Source inspection establishes
  the ordering; the present quality set does not exhaustively quantify this.
- Default scope selection chooses a named branch before a worktree. Task/session
  variants have optional branch parents but no worktree-parent field. Avoid
  illustrating an unconditional worktree -> task -> session chain.
- The SDK's directory convenience method chooses repository scope, whereas CLI
  active scope can be branch scope. Integrations must choose deliberately.
- Hybrid retrieval uses stored hash vectors and full scoped vector scans. The
  scale timing suite measures lexical/context APIs, not 100k-vector retrieval.
- Context assembly uses a UTF-8 byte-length/4 estimate, clamps its budget to at
  least 128, and fits whole blocks. It does not use a provider tokenizer.

## Evidence boundaries

No measured runtime latency is evidence of improved autonomous coding accuracy.
The small live pilot permits ordinary documentation in both conditions and cannot
establish a treatment effect. Default model selection, instruction adherence,
provider caching and execution order remain confounders. Token fields are the
provider's counters; cache fields may not be additive. No new paid resources are
used. No private user transcripts or real memory contents are retained.

The generated retrieval corpus is richer than repeated exact matches but remains
synthetic. Three seeds, six relevance queries, finite concurrency bursts and two
process termination cases are limited coverage. Cross-process recovery after
acknowledged writes is not power-loss durability validation. WAL with synchronous
NORMAL does not justify claiming every acknowledged write survives power loss.
OS cache is warm for reopened-connection trials. Laptop background activity and
thermal conditions were not controlled. RSS is whole-process maximum, not query
allocation. No multi-host filesystem or cross-machine synchronization is tested.

Pattern redaction is not a complete secret detector. Scope checks are application
policy for trusted callers, not isolation from malicious same-user processes.
Untrusted-data markers do not guarantee model resistance to prompt injection.
Logical deletion does not establish physical erasure of WAL, backups or SSD
blocks. Restricted SQL uses a scoped in-memory copy and resource limits; this
adds copying overhead and does not make the source database an OS sandbox.

No substantive production fix is bundled with this evaluation. Deadline checks,
automatic cache invalidation and post-filter candidate recall deserve separate
reviewable changes with regression tests if the maintainer chooses to implement
them.
