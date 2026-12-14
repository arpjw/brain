use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Result;
use crate::id::{EventId, SessionId};
use crate::memory::AgentIdentity;
use crate::scope::MemoryScope;

/// Normalized event categories accepted from heterogeneous agent harnesses.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    SessionStarted,
    SessionEnded,
    TaskStarted,
    TaskUpdated,
    TaskCompleted,
    DecisionRecorded,
    MemoryCreated,
    MemoryRevised,
    MemoryRetracted,
    ToolExecuted,
    TestExecuted,
    FileModified,
    ExperimentStarted,
    ExperimentCompleted,
    CheckpointCreated,
    HandoffCreated,
    Unknown(String),
}

impl EventKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::SessionStarted => "session.started",
            Self::SessionEnded => "session.ended",
            Self::TaskStarted => "task.started",
            Self::TaskUpdated => "task.updated",
            Self::TaskCompleted => "task.completed",
            Self::DecisionRecorded => "decision.recorded",
            Self::MemoryCreated => "memory.created",
            Self::MemoryRevised => "memory.revised",
            Self::MemoryRetracted => "memory.retracted",
            Self::ToolExecuted => "tool.executed",
            Self::TestExecuted => "test.executed",
            Self::FileModified => "file.modified",
            Self::ExperimentStarted => "experiment.started",
            Self::ExperimentCompleted => "experiment.completed",
            Self::CheckpointCreated => "checkpoint.created",
            Self::HandoffCreated => "handoff.created",
            Self::Unknown(other) => other.as_str(),
        }
    }
}

impl fmt::Display for EventKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EventKind {
    type Err = crate::error::BrainError;

    fn from_str(s: &str) -> Result<Self> {
        Ok(match s.trim() {
            "session.started" => Self::SessionStarted,
            "session.ended" => Self::SessionEnded,
            "task.started" => Self::TaskStarted,
            "task.updated" => Self::TaskUpdated,
            "task.completed" => Self::TaskCompleted,
            "decision.recorded" => Self::DecisionRecorded,
            "memory.created" => Self::MemoryCreated,
            "memory.revised" => Self::MemoryRevised,
            "memory.retracted" => Self::MemoryRetracted,
            "tool.executed" => Self::ToolExecuted,
            "test.executed" => Self::TestExecuted,
            "file.modified" => Self::FileModified,
            "experiment.started" => Self::ExperimentStarted,
            "experiment.completed" => Self::ExperimentCompleted,
            "checkpoint.created" => Self::CheckpointCreated,
            "handoff.created" => Self::HandoffCreated,
            other => Self::Unknown(other.to_string()),
        })
    }
}

/// Versioned normalized event envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub id: EventId,
    pub schema_version: u32,
    pub kind: EventKind,
    pub source: AgentIdentity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    pub scope: MemoryScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    pub timestamp: DateTime<Utc>,
    pub payload: Value,
}

/// Request to ingest a normalized event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestEventRequest {
    pub kind: EventKind,
    pub source: AgentIdentity,
    #[serde(default)]
    pub session_id: Option<SessionId>,
    pub scope: MemoryScope,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub timestamp: Option<DateTime<Utc>>,
    pub payload: Value,
}
