//! Core domain types, scope isolation rules, validation, deterministic secret redaction,
//! and Git-aware project identity for `brain`.
//!
//! `brain-core` has zero dependency on SQLite, CLI, MCP, harness adapters, or model providers.

pub mod checkpoint;
pub mod config;
pub mod error;
pub mod event;
pub mod git;
pub mod id;
pub mod memory;
pub mod redaction;
pub mod scope;
pub mod validation;

pub use checkpoint::{Checkpoint, CreateCheckpointRequest, CreateHandoffRequest, Handoff, Session};
pub use config::BrainConfig;
pub use error::{BrainError, Result};
pub use event::{EventEnvelope, EventKind, IngestEventRequest};
pub use git::{ConfigStamp, ProjectIdentity};
pub use id::{
    CheckpointId, ConflictId, EventId, HandoffId, MemoryId, RepositoryId, SessionId, TaskId,
    WorkspaceId,
};
pub use memory::{
    AgentIdentity, CURRENT_SCHEMA_VERSION, ConflictStatus, CreateMemoryRequest, EvidenceKind,
    EvidenceRef, HeuristicConfidence, Importance, Memory, MemoryConflict, MemoryKind,
    MemoryRevision, MemoryStatus, Provenance, ReviseMemoryRequest, SourceKind, content_fingerprint,
};
pub use redaction::{RedactionFinding, RedactionResult, redact_text, scan_suspicious_indicators};
pub use scope::{MemoryScope, ScopeKind};
pub use validation::{
    MAX_CONTENT_BYTES, MAX_EVIDENCE_REFS, MAX_LIST_ITEMS, MAX_TAG_BYTES, MAX_TAGS, MAX_TITLE_BYTES,
    validate_checkpoint_request, validate_create_memory, validate_evidence_ref,
    validate_revise_memory, validate_scope,
};
