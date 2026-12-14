use std::fmt::Write as _;
use std::str::FromStr;

use brain_core::{
    BrainError, CURRENT_SCHEMA_VERSION, CreateMemoryRequest, Memory, MemoryScope, Result,
    SourceKind,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::store::BrainStore;

/// Supported export/import serialization formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Jsonl,
    Markdown,
}

impl FromStr for ExportFormat {
    type Err = BrainError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "jsonl" | "ndjson" => Ok(Self::Jsonl),
            "md" | "markdown" => Ok(Self::Markdown),
            other => Err(BrainError::Validation(format!(
                "unsupported export format '{other}'; expected json, jsonl, or markdown"
            ))),
        }
    }
}

/// Self-describing export envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportBundle {
    pub schema_version: u32,
    pub exported_at: DateTime<Utc>,
    pub scope: MemoryScope,
    pub memories: Vec<Memory>,
}

/// Summary of an import operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportReport {
    pub imported: usize,
    pub deduplicated: usize,
    pub redactions_applied: u32,
}

/// Export memories visible from `authorized_scope` in the requested open format.
pub fn export_memories(
    store: &BrainStore,
    authorized_scope: &MemoryScope,
    include_historical: bool,
    format: ExportFormat,
) -> Result<String> {
    let memories = store.list_memories(authorized_scope, include_historical, 100_000, 0)?;

    match format {
        ExportFormat::Json => {
            let bundle = ExportBundle {
                schema_version: CURRENT_SCHEMA_VERSION,
                exported_at: Utc::now(),
                scope: authorized_scope.clone(),
                memories,
            };
            serde_json::to_string_pretty(&bundle)
                .map_err(|e| BrainError::Serialization(e.to_string()))
        }
        ExportFormat::Jsonl => {
            let mut out = String::new();
            for mem in &memories {
                let line = serde_json::to_string(mem)
                    .map_err(|e| BrainError::Serialization(e.to_string()))?;
                out.push_str(&line);
                out.push('\n');
            }
            Ok(out)
        }
        ExportFormat::Markdown => {
            let mut out = String::new();
            let _ = writeln!(out, "# brain memory export");
            let _ = writeln!(out);
            let _ = writeln!(out, "- Scope: `{}`", authorized_scope.canonical_key());
            let _ = writeln!(out, "- Schema version: `{CURRENT_SCHEMA_VERSION}`");
            let _ = writeln!(out, "- Records: {}", memories.len());
            let _ = writeln!(out);
            for mem in &memories {
                let title = mem.title.as_deref().unwrap_or("(untitled)");
                let _ = writeln!(out, "## [{}] {} (`{}`)", mem.kind, title, mem.id);
                let _ = writeln!(
                    out,
                    "- Status: `{}` | Scope: `{}` | Revision: {} | Source: `{}`",
                    mem.status,
                    mem.scope.canonical_key(),
                    mem.revision,
                    mem.provenance.source_kind
                );
                if !mem.tags.is_empty() {
                    let _ = writeln!(out, "- Tags: {}", mem.tags.join(", "));
                }
                let _ = writeln!(out);
                let _ = writeln!(out, "{}", mem.content);
                let _ = writeln!(out);
            }
            Ok(out)
        }
    }
}

/// Validate and import memories from JSON or JSONL without allowing scope escalation.
pub fn import_memories(
    store: &mut BrainStore,
    raw: &str,
    format: ExportFormat,
    authorized_scope: &MemoryScope,
) -> Result<ImportReport> {
    let records: Vec<Memory> = match format {
        ExportFormat::Json => {
            let bundle: ExportBundle = serde_json::from_str(raw)
                .map_err(|e| BrainError::Validation(format!("invalid JSON export bundle: {e}")))?;
            if bundle.schema_version != CURRENT_SCHEMA_VERSION {
                return Err(BrainError::Validation(format!(
                    "unsupported export schema_version {} (expected {CURRENT_SCHEMA_VERSION})",
                    bundle.schema_version
                )));
            }
            bundle.memories
        }
        ExportFormat::Jsonl => {
            let mut recs = Vec::new();
            for (idx, line) in raw.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let mem: Memory = serde_json::from_str(trimmed).map_err(|e| {
                    BrainError::Validation(format!("invalid JSONL on line {}: {e}", idx + 1))
                })?;
                if mem.schema_version != CURRENT_SCHEMA_VERSION {
                    return Err(BrainError::Validation(format!(
                        "unsupported schema_version {} on line {}",
                        mem.schema_version,
                        idx + 1
                    )));
                }
                recs.push(mem);
            }
            recs
        }
        ExportFormat::Markdown => {
            return Err(BrainError::Validation(
                "markdown is a human-inspection export format; import requires json or jsonl"
                    .into(),
            ));
        }
    };

    // Pre-validate every record's scope before writing anything so malicious imports fail atomically.
    for mem in &records {
        if !authorized_scope.can_read(&mem.scope) {
            return Err(BrainError::ScopeDenied(format!(
                "import rejected: record '{}' targets unauthorized scope '{}' (allowed under '{}')",
                mem.id,
                mem.scope.canonical_key(),
                authorized_scope.canonical_key()
            )));
        }
    }

    let mut imported = 0usize;
    let mut deduplicated = 0usize;
    let mut redactions_applied = 0u32;

    for mem in records {
        let mut prov = mem.provenance;
        prov.source_kind = SourceKind::Imported;
        let req = CreateMemoryRequest {
            kind: mem.kind,
            scope: mem.scope,
            title: mem.title,
            content: mem.content,
            status: Some(mem.status),
            provenance: prov,
            evidence: mem.evidence,
            tags: mem.tags,
            importance: mem.importance,
            confidence: mem.confidence,
            valid_from: mem.valid_from,
            valid_until: mem.valid_until,
            supersedes: None,
        };
        let outcome = store.remember(req)?;
        redactions_applied = redactions_applied.saturating_add(outcome.redactions_applied);
        if outcome.deduplicated {
            deduplicated += 1;
        } else {
            imported += 1;
        }
    }

    Ok(ImportReport {
        imported,
        deduplicated,
        redactions_applied,
    })
}
