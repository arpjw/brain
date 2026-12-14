use crate::checkpoint::CreateCheckpointRequest;
use crate::error::{BrainError, Result};
use crate::memory::{CreateMemoryRequest, EvidenceKind, EvidenceRef, ReviseMemoryRequest};
use crate::scope::MemoryScope;

pub const MAX_CONTENT_BYTES: usize = 32 * 1024;
pub const MAX_TITLE_BYTES: usize = 256;
pub const MAX_TAGS: usize = 32;
pub const MAX_TAG_BYTES: usize = 64;
pub const MAX_EVIDENCE_REFS: usize = 32;
pub const MAX_EVIDENCE_TARGET_BYTES: usize = 512;
pub const MAX_LIST_ITEMS: usize = 64;
pub const MAX_LIST_ITEM_BYTES: usize = 1024;
pub const MAX_EVENT_PAYLOAD_BYTES: usize = 64 * 1024;

pub fn validate_scope(scope: &MemoryScope) -> Result<()> {
    match scope {
        MemoryScope::Branch { branch, .. } => {
            if branch.trim().is_empty() || branch.len() > 256 {
                return Err(BrainError::Validation(
                    "branch name must be 1..=256 characters".into(),
                ));
            }
            if branch.contains("..") || branch.contains('\0') {
                return Err(BrainError::Validation(
                    "branch name contains forbidden sequence".into(),
                ));
            }
        }
        MemoryScope::Worktree { worktree_id, .. }
            if worktree_id.trim().is_empty() || worktree_id.len() > 256 =>
        {
            return Err(BrainError::Validation(
                "worktree_id must be 1..=256 characters".into(),
            ));
        }
        _ => {}
    }
    Ok(())
}

pub fn validate_tags(tags: &[String]) -> Result<()> {
    if tags.len() > MAX_TAGS {
        return Err(BrainError::Validation(format!(
            "too many tags ({} > max {MAX_TAGS})",
            tags.len()
        )));
    }
    for tag in tags {
        let t = tag.trim();
        if t.is_empty() || t.len() > MAX_TAG_BYTES {
            return Err(BrainError::Validation(format!(
                "tag length must be 1..={MAX_TAG_BYTES} bytes"
            )));
        }
        if t.contains('\0') || t.contains('\n') {
            return Err(BrainError::Validation(
                "tag contains invalid control characters".into(),
            ));
        }
    }
    Ok(())
}

pub fn validate_evidence_ref(ev: &EvidenceRef) -> Result<()> {
    let target = ev.target.trim();
    if target.is_empty() || target.len() > MAX_EVIDENCE_TARGET_BYTES {
        return Err(BrainError::Validation(format!(
            "evidence target must be 1..={MAX_EVIDENCE_TARGET_BYTES} bytes"
        )));
    }
    if target.contains('\0') {
        return Err(BrainError::Validation(
            "evidence target contains NUL byte".into(),
        ));
    }
    if matches!(ev.kind, EvidenceKind::FilePath | EvidenceKind::CodeLocation) {
        if target.starts_with('/')
            || target.starts_with('\\')
            || target.contains(':') && target.chars().nth(1) == Some(':')
        {
            return Err(BrainError::Validation(
                "evidence file paths must be repository-relative, not absolute".into(),
            ));
        }
        for part in target.split(['/', '\\']) {
            if part == ".." {
                return Err(BrainError::Validation(
                    "evidence file path must not contain path traversal ('..')".into(),
                ));
            }
        }
    }
    if let Some(summary) = &ev.summary {
        if summary.len() > 512 {
            return Err(BrainError::Validation(
                "evidence summary exceeds 512 bytes".into(),
            ));
        }
    }
    Ok(())
}

pub fn validate_create_memory(req: &CreateMemoryRequest) -> Result<()> {
    validate_scope(&req.scope)?;
    let content = req.content.trim();
    if content.is_empty() {
        return Err(BrainError::Validation(
            "memory content must not be empty".into(),
        ));
    }
    if req.content.len() > MAX_CONTENT_BYTES {
        return Err(BrainError::Validation(format!(
            "memory content exceeds maximum size of {MAX_CONTENT_BYTES} bytes"
        )));
    }
    if let Some(title) = &req.title {
        if title.len() > MAX_TITLE_BYTES {
            return Err(BrainError::Validation(format!(
                "memory title exceeds maximum size of {MAX_TITLE_BYTES} bytes"
            )));
        }
    }
    if req.evidence.len() > MAX_EVIDENCE_REFS {
        return Err(BrainError::Validation(format!(
            "too many evidence refs ({} > max {MAX_EVIDENCE_REFS})",
            req.evidence.len()
        )));
    }
    for ev in &req.evidence {
        validate_evidence_ref(ev)?;
    }
    validate_tags(&req.tags)?;
    if let (Some(from), Some(until)) = (req.valid_from, req.valid_until) {
        if until < from {
            return Err(BrainError::Validation(
                "valid_until cannot be earlier than valid_from".into(),
            ));
        }
    }
    Ok(())
}

pub fn validate_revise_memory(req: &ReviseMemoryRequest) -> Result<()> {
    if let Some(content) = &req.content {
        if content.trim().is_empty() {
            return Err(BrainError::Validation(
                "revised memory content must not be empty".into(),
            ));
        }
        if content.len() > MAX_CONTENT_BYTES {
            return Err(BrainError::Validation(format!(
                "revised memory content exceeds maximum size of {MAX_CONTENT_BYTES} bytes"
            )));
        }
    }
    if let Some(title) = &req.title {
        if title.len() > MAX_TITLE_BYTES {
            return Err(BrainError::Validation(format!(
                "revised memory title exceeds maximum size of {MAX_TITLE_BYTES} bytes"
            )));
        }
    }
    if let Some(tags) = &req.tags {
        validate_tags(tags)?;
    }
    Ok(())
}

fn validate_string_list(name: &str, items: &[String]) -> Result<()> {
    if items.len() > MAX_LIST_ITEMS {
        return Err(BrainError::Validation(format!(
            "{name} exceeds maximum item count of {MAX_LIST_ITEMS}"
        )));
    }
    for item in items {
        if item.len() > MAX_LIST_ITEM_BYTES {
            return Err(BrainError::Validation(format!(
                "item in {name} exceeds {MAX_LIST_ITEM_BYTES} bytes"
            )));
        }
    }
    Ok(())
}

pub fn validate_checkpoint_request(req: &CreateCheckpointRequest) -> Result<()> {
    validate_scope(&req.scope)?;
    if req.objective.trim().is_empty() || req.objective.len() > 2048 {
        return Err(BrainError::Validation(
            "checkpoint objective must be 1..=2048 bytes".into(),
        ));
    }
    validate_string_list("completed", &req.completed)?;
    validate_string_list("remaining", &req.remaining)?;
    validate_string_list("blockers", &req.blockers)?;
    validate_string_list("relevant_files", &req.relevant_files)?;
    validate_string_list("decisions", &req.decisions)?;
    validate_string_list("failed_attempts", &req.failed_attempts)?;
    validate_string_list("open_questions", &req.open_questions)?;
    for path in &req.relevant_files {
        if path.starts_with('/') || path.split(['/', '\\']).any(|p| p == "..") {
            return Err(BrainError::Validation(format!(
                "checkpoint relevant_files entry '{path}' must be repository-relative without '..'"
            )));
        }
    }
    for ev in &req.evidence {
        validate_evidence_ref(ev)?;
    }
    Ok(())
}
