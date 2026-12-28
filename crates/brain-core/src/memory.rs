use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{BrainError, Result};
use crate::id::{ConflictId, EventId, MemoryId, RepositoryId, SessionId};
use crate::scope::MemoryScope;

/// Current domain schema version for persisted memories and exports.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Structured ontology categories for memories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    Semantic,
    Episodic,
    Procedural,
    Decision,
    Working,
    Preference,
    Negative,
}

impl MemoryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Semantic => "semantic",
            Self::Episodic => "episodic",
            Self::Procedural => "procedural",
            Self::Decision => "decision",
            Self::Working => "working",
            Self::Preference => "preference",
            Self::Negative => "negative",
        }
    }
}

impl fmt::Display for MemoryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MemoryKind {
    type Err = BrainError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "semantic" | "fact" => Ok(Self::Semantic),
            "episodic" | "event" => Ok(Self::Episodic),
            "procedural" | "procedure" | "workflow" => Ok(Self::Procedural),
            "decision" | "adr" => Ok(Self::Decision),
            "working" | "task" => Ok(Self::Working),
            "preference" | "pref" => Ok(Self::Preference),
            "negative" | "failed_attempt" | "disproven" => Ok(Self::Negative),
            other => Err(BrainError::Validation(format!(
                "unknown memory kind '{other}'; expected semantic, episodic, procedural, decision, working, preference, or negative"
            ))),
        }
    }
}

/// Epistemic status state machine for memories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryStatus {
    Proposed,
    Active,
    Verified,
    Disputed,
    Superseded,
    Retracted,
    Expired,
}

impl MemoryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Active => "active",
            Self::Verified => "verified",
            Self::Disputed => "disputed",
            Self::Superseded => "superseded",
            Self::Retracted => "retracted",
            Self::Expired => "expired",
        }
    }

    /// Whether this status should be returned by default current-context retrieval.
    pub fn is_current(self) -> bool {
        matches!(
            self,
            Self::Proposed | Self::Active | Self::Verified | Self::Disputed
        )
    }

    /// Validate state transitions so terminal states cannot silently resurrect without explicit supersession.
    pub fn can_transition_to(self, target: Self) -> bool {
        if self == target {
            return true;
        }
        match self {
            Self::Proposed => matches!(
                target,
                Self::Active
                    | Self::Verified
                    | Self::Disputed
                    | Self::Superseded
                    | Self::Retracted
                    | Self::Expired
            ),
            Self::Active => matches!(
                target,
                Self::Verified
                    | Self::Disputed
                    | Self::Superseded
                    | Self::Retracted
                    | Self::Expired
            ),
            Self::Verified => matches!(
                target,
                Self::Disputed | Self::Superseded | Self::Retracted | Self::Expired
            ),
            Self::Disputed => matches!(
                target,
                Self::Active | Self::Verified | Self::Superseded | Self::Retracted | Self::Expired
            ),
            Self::Superseded | Self::Retracted | Self::Expired => false,
        }
    }
}

impl fmt::Display for MemoryStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MemoryStatus {
    type Err = BrainError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "proposed" => Ok(Self::Proposed),
            "active" => Ok(Self::Active),
            "verified" => Ok(Self::Verified),
            "disputed" => Ok(Self::Disputed),
            "superseded" => Ok(Self::Superseded),
            "retracted" => Ok(Self::Retracted),
            "expired" => Ok(Self::Expired),
            other => Err(BrainError::Validation(format!(
                "unknown memory status '{other}'"
            ))),
        }
    }
}

/// Relative importance weight for ranking and context budgeting.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum Importance {
    Low,
    #[default]
    Normal,
    High,
    Critical,
}

impl Importance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }

    pub fn weight(self) -> f64 {
        match self {
            Self::Low => 0.25,
            Self::Normal => 0.5,
            Self::High => 0.8,
            Self::Critical => 1.0,
        }
    }
}

impl fmt::Display for Importance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Importance {
    type Err = BrainError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Ok(Self::Low),
            "normal" | "medium" => Ok(Self::Normal),
            "high" => Ok(Self::High),
            "critical" => Ok(Self::Critical),
            other => Err(BrainError::Validation(format!(
                "unknown importance '{other}'; expected low, normal, high, or critical"
            ))),
        }
    }
}

/// Explicitly non-calibrated, agent-reported or heuristic confidence score in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeuristicConfidence {
    pub value: f32,
    pub is_heuristic: bool,
}

impl HeuristicConfidence {
    pub fn agent_reported(value: f32) -> Result<Self> {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(BrainError::Validation(
                "heuristic confidence must be a finite number in [0.0, 1.0]".into(),
            ));
        }
        Ok(Self {
            value,
            is_heuristic: true,
        })
    }
}

/// Origin category of a memory, distinguishing user declarations, tool outputs, and agent inferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    UserDeclared,
    ToolObserved,
    AgentInferred,
    HookIngested,
    Imported,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UserDeclared => "user_declared",
            Self::ToolObserved => "tool_observed",
            Self::AgentInferred => "agent_inferred",
            Self::HookIngested => "hook_ingested",
            Self::Imported => "imported",
        }
    }

    pub fn evidence_weight(self) -> f64 {
        match self {
            Self::UserDeclared => 1.0,
            Self::ToolObserved => 0.9,
            Self::HookIngested => 0.7,
            Self::AgentInferred => 0.5,
            Self::Imported => 0.4,
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SourceKind {
    type Err = BrainError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "user_declared" | "user" => Ok(Self::UserDeclared),
            "tool_observed" | "tool" => Ok(Self::ToolObserved),
            "agent_inferred" | "agent" => Ok(Self::AgentInferred),
            "hook_ingested" | "hook" => Ok(Self::HookIngested),
            "imported" | "import" => Ok(Self::Imported),
            other => Err(BrainError::Validation(format!(
                "unknown source kind '{other}'"
            ))),
        }
    }
}

/// Identity of an AI agent or harness interacting with `brain`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgentIdentity {
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<String>,
}

impl AgentIdentity {
    pub fn new(harness: impl Into<String>) -> Self {
        Self {
            harness: harness.into(),
            model: None,
            instance_id: None,
        }
    }
}

/// Required provenance metadata for every persisted memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    pub source_kind: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<EventId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub recorded_at: DateTime<Utc>,
}

impl Provenance {
    pub fn user_cli(repository_id: Option<RepositoryId>, commit: Option<String>) -> Self {
        Self {
            source_kind: SourceKind::UserDeclared,
            agent: Some(AgentIdentity::new("cli")),
            session_id: None,
            event_id: None,
            repository_id,
            commit,
            recorded_at: Utc::now(),
        }
    }
}

/// Category of an evidence pointer attached to a memory or checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    GitCommit,
    FilePath,
    CodeLocation,
    TestResult,
    ExperimentId,
    CheckpointRef,
    UserDeclaration,
    ToolEvent,
}

/// Compact, versioned reference to supporting evidence (never triggers unauthorized file reads).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceRef {
    pub kind: EvidenceKind,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
}

/// Core persisted memory record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub id: MemoryId,
    pub schema_version: u32,
    pub kind: MemoryKind,
    pub scope: MemoryScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub content: String,
    pub content_hash: String,
    pub status: MemoryStatus,
    pub provenance: Provenance,
    #[serde(default)]
    pub evidence: Vec<EvidenceRef>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub importance: Importance,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<HeuristicConfidence>,
    #[serde(default)]
    pub redaction_count: u32,
    #[serde(default)]
    pub suspicious_flags: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<DateTime<Utc>>,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<MemoryId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<MemoryId>,
}

impl Memory {
    /// Whether default retrieval may return this memory: a current status and no passed deadline.
    pub fn is_current_at(&self, now: DateTime<Utc>) -> bool {
        self.status.is_current() && self.valid_until.is_none_or(|until| until > now)
    }
}

/// Immutable snapshot of a memory at a prior revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryRevision {
    pub memory_id: MemoryId,
    pub revision: u64,
    pub title: Option<String>,
    pub content: String,
    pub status: MemoryStatus,
    pub reason: Option<String>,
    pub recorded_at: DateTime<Utc>,
}

/// Status of an explicit contradiction between two memories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictStatus {
    Open,
    Resolved,
    Dismissed,
}

impl ConflictStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resolved => "resolved",
            Self::Dismissed => "dismissed",
        }
    }
}

/// Explicit disagreement record between two memories in compatible scopes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryConflict {
    pub id: ConflictId,
    pub memory_a: MemoryId,
    pub memory_b: MemoryId,
    pub scope: MemoryScope,
    pub description: String,
    pub status: ConflictStatus,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<DateTime<Utc>>,
}

/// Request to create a new memory record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateMemoryRequest {
    pub kind: MemoryKind,
    pub scope: MemoryScope,
    #[serde(default)]
    pub title: Option<String>,
    pub content: String,
    #[serde(default)]
    pub status: Option<MemoryStatus>,
    pub provenance: Provenance,
    #[serde(default)]
    pub evidence: Vec<EvidenceRef>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub importance: Importance,
    #[serde(default)]
    pub confidence: Option<HeuristicConfidence>,
    #[serde(default)]
    pub valid_from: Option<DateTime<Utc>>,
    #[serde(default)]
    pub valid_until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub supersedes: Option<MemoryId>,
}

/// Request to revise an existing memory with optional optimistic concurrency check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviseMemoryRequest {
    pub memory_id: MemoryId,
    #[serde(default)]
    pub expected_revision: Option<u64>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub status: Option<MemoryStatus>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub importance: Option<Importance>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Deterministic SHA-256 fingerprint of normalized memory content for exact deduplication.
pub fn content_fingerprint(kind: MemoryKind, scope: &MemoryScope, content: &str) -> String {
    let normalized: String = content
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut hasher = Sha256::new();
    hasher.update(kind.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(scope.canonical_key().as_bytes());
    hasher.update(b"\0");
    hasher.update(normalized.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
