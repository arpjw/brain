use thiserror::Error;

/// Core error type for `brain` operations.
#[derive(Debug, Error)]
pub enum BrainError {
    #[error("validation error: {0}")]
    Validation(String),

    #[error("invalid state transition from {from} to {to}")]
    InvalidStateTransition { from: String, to: String },

    #[error("scope authorization denied: {0}")]
    ScopeDenied(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("revision conflict for {id}: expected revision {expected}, found {actual}")]
    RevisionConflict {
        id: String,
        expected: u64,
        actual: u64,
    },

    #[error("duplicate record: {0}")]
    Duplicate(String),

    #[error("configuration error: {0}")]
    Config(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("migration error: {0}")]
    Migration(String),

    #[error("serialization error: {0}")]
    Serialization(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, BrainError>;
