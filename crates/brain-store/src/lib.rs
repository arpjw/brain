//! Bundled SQLite persistence engine for `brain`.
//!
//! Features:
//! - WAL mode, `foreign_keys = ON`, and configurable `busy_timeout`.
//! - Forward-only transactional schema migrations (`schema_migrations`).
//! - FTS5 full-text index synchronized inside every write/update/delete transaction.
//! - Optimistic concurrency revisions, explicit supersession, and contradiction records.
//! - Sessions, task checkpoints, cross-agent handoffs, and idempotent event ingestion.
//! - Validated JSON, JSONL, and Markdown export/import.

pub mod devtools;
pub mod event_log;
pub mod export;
pub mod identity;
pub mod migrations;
pub mod store;

pub use devtools::{
    BlameCommit, FileBlameReport, ReplayReport, StaleMemoryItem, StalenessReport, TeamSyncReport,
    install_git_hooks, shell_quote,
};
pub use event_log::{
    EventKindStat, EventLogDescription, EventNote, EventRecord, EventSearchHit, HotCacheEntry,
    SessionSummary, SqlQueryResult,
};
pub use export::{ExportBundle, ExportFormat, ImportReport, export_memories, import_memories};
pub use identity::ProjectReconciliation;
pub use migrations::LATEST_MIGRATION_VERSION;
pub use store::{
    AccessStatsMap, BrainStore, CURRENT_MEMORY_SQL, DoctorReport, IngestOutcome, MemoryLink,
    RememberOutcome, StatusSummary, SweepReport,
};
