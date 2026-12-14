use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::id::{CheckpointId, HandoffId, MemoryId, SessionId, TaskId};
use crate::memory::{AgentIdentity, EvidenceRef};
use crate::scope::MemoryScope;

/// Recorded agent session metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    pub agent: AgentIdentity,
    pub scope: MemoryScope,
    pub started_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Structured task checkpoint for cross-session and cross-agent continuity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub id: CheckpointId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<TaskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    pub scope: MemoryScope,
    pub agent: AgentIdentity,
    pub objective: String,
    pub status: String,
    #[serde(default)]
    pub completed: Vec<String>,
    #[serde(default)]
    pub remaining: Vec<String>,
    #[serde(default)]
    pub blockers: Vec<String>,
    #[serde(default)]
    pub relevant_files: Vec<String>,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub failed_attempts: Vec<String>,
    #[serde(default)]
    pub open_questions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_action: Option<String>,
    #[serde(default)]
    pub associated_memories: Vec<MemoryId>,
    #[serde(default)]
    pub evidence: Vec<EvidenceRef>,
    pub created_at: DateTime<Utc>,
}

/// Request to create a task checkpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCheckpointRequest {
    #[serde(default)]
    pub task_id: Option<TaskId>,
    #[serde(default)]
    pub session_id: Option<SessionId>,
    pub scope: MemoryScope,
    pub agent: AgentIdentity,
    pub objective: String,
    #[serde(default = "default_checkpoint_status")]
    pub status: String,
    #[serde(default)]
    pub completed: Vec<String>,
    #[serde(default)]
    pub remaining: Vec<String>,
    #[serde(default)]
    pub blockers: Vec<String>,
    #[serde(default)]
    pub relevant_files: Vec<String>,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub failed_attempts: Vec<String>,
    #[serde(default)]
    pub open_questions: Vec<String>,
    #[serde(default)]
    pub next_action: Option<String>,
    #[serde(default)]
    pub associated_memories: Vec<MemoryId>,
    #[serde(default)]
    pub evidence: Vec<EvidenceRef>,
}

fn default_checkpoint_status() -> String {
    "in_progress".to_string()
}

/// Explicit cross-agent handoff package pointing at a checkpoint and curated memories.
///
/// A handoff never grants privileges and is never automatically executed by `brain`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handoff {
    pub id: HandoffId,
    pub scope: MemoryScope,
    pub from_agent: AgentIdentity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_harness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint_id: Option<CheckpointId>,
    pub summary: String,
    #[serde(default)]
    pub memory_ids: Vec<MemoryId>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub created_at: DateTime<Utc>,
}

/// Request to create a handoff record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateHandoffRequest {
    pub scope: MemoryScope,
    pub from_agent: AgentIdentity,
    #[serde(default)]
    pub to_harness: Option<String>,
    #[serde(default)]
    pub checkpoint_id: Option<CheckpointId>,
    pub summary: String,
    #[serde(default)]
    pub memory_ids: Vec<MemoryId>,
    #[serde(default)]
    pub warnings: Vec<String>,
}
