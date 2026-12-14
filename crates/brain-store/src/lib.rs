//! Bundled SQLite persistence engine for `brain`.
//!
//! Features:
//! - WAL mode, `foreign_keys = ON`, and configurable `busy_timeout`.
//! - Forward-only transactional schema migrations (`schema_migrations`).
//! - FTS5 full-text index synchronized inside every write/update/delete transaction.
//! - Optimistic concurrency revisions, explicit supersession, and contradiction records.
//! - Sessions, task checkpoints, cross-agent handoffs, and idempotent event ingestion.
//! - Validated JSON, JSONL, and Markdown export/import.

pub mod export;
pub mod migrations;
pub mod store;

pub use export::{ExportBundle, ExportFormat, ImportReport, export_memories, import_memories};
pub use migrations::LATEST_MIGRATION_VERSION;
pub use store::{
    BrainStore, DoctorReport, IngestOutcome, MemoryLink, RememberOutcome, StatusSummary,
    SweepReport,
};
