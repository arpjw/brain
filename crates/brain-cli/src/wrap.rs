//! `brain wrap`: run a command transparently, then remember its failure or recovery.

use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::time::Instant;

use brain_core::{
    AgentIdentity, CreateMemoryRequest, EventKind, Importance, IngestEventRequest, Memory,
    MemoryKind, MemoryScope, ProjectIdentity, Provenance, Result, SourceKind, content_fingerprint,
    redact_text,
};
use brain_retrieval::{SearchQuery, search_memories};
use brain_store::BrainStore;
use chrono::Utc;
use serde_json::json;

/// Raw output kept for redaction; only the last `TAIL_CHARS` of the redacted text are stored.
const CAPTURE_BYTES: usize = 64 * 1024;
const TAIL_CHARS: usize = 2000;

/// Result of a wrapped command.
pub struct CommandRun {
    pub exit_code: i32,
    elapsed_ms: u64,
    tail: String,
}

/// Run `command` with inherited stdin, streaming its output while keeping the end of it.
pub fn run_command(command: &[String], cwd: &Path) -> io::Result<CommandRun> {
    let started = Instant::now();
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .current_dir(cwd)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    let captured = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        s.spawn(|| tee(stderr, io::stderr(), &captured));
        tee(stdout, io::stdout(), &captured);
    });
    let status = child.wait()?;

    let captured = captured.into_inner().unwrap_or_default();
    let text = redact_text(String::from_utf8_lossy(&captured).trim()).redacted;
    let skip = text.chars().count().saturating_sub(TAIL_CHARS);
    Ok(CommandRun {
        exit_code: exit_code(status),
        elapsed_ms: started.elapsed().as_millis() as u64,
        tail: text.chars().skip(skip).collect(),
    })
}

fn tee(mut from: impl Read, mut to: impl Write, captured: &Mutex<Vec<u8>>) {
    let mut buf = [0u8; 8192];
    let mut writable = true;
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        // Keep draining after a closed pipe so the child is not blocked.
        writable = writable && to.write_all(&buf[..n]).and_then(|()| to.flush()).is_ok();
        if let Ok(mut all) = captured.lock() {
            all.extend_from_slice(&buf[..n]);
            if all.len() > 2 * CAPTURE_BYTES {
                let excess = all.len() - CAPTURE_BYTES;
                all.drain(..excess);
            }
        }
    }
}

fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(1)
}

fn clip(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_string(),
    }
}

/// Record the run. A failure replaces the previous outcome of this exact command; a success is
/// only recorded when it resolves an earlier failure of this exact command in this directory.
pub fn record_run(
    store: &mut BrainStore,
    scope: &MemoryScope,
    project: &ProjectIdentity,
    cwd: &Path,
    command: &[String],
    run: &CommandRun,
) -> Result<()> {
    let CommandRun {
        exit_code,
        elapsed_ms,
        tail,
    } = run;
    let full_command = redact_text(&command.join(" ")).redacted;
    let shown = clip(&full_command, 500);
    let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let subdir = cwd.strip_prefix(&project.root_path).unwrap_or(&cwd);
    let identity = format!(
        "{}\0{}",
        redact_text(&command.join("\0")).redacted,
        subdir.display()
    );
    let fingerprint = content_fingerprint(MemoryKind::Negative, scope, &identity);
    let command_tag = format!("cmd:{}", &fingerprint[..24]);
    let cache_key = format!("failed_cmd.{}", &fingerprint[..24]);

    store.ingest_event(IngestEventRequest {
        kind: EventKind::TestExecuted,
        source: AgentIdentity::new("brain-wrap"),
        session_id: None,
        scope: scope.clone(),
        idempotency_key: None,
        timestamp: Some(Utc::now()),
        payload: json!({
            "command": clip(&full_command, 4000),
            "exit_code": exit_code,
            "elapsed_ms": elapsed_ms,
            "passed": *exit_code == 0,
            "output_tail": tail,
        }),
    })?;

    let previous = previous_outcome(store, scope, &command_tag)?;
    let (kind, title, content, outcome_tag) = if *exit_code == 0 {
        store.hot_cache_invalidate(scope, &cache_key, None)?;
        if !previous.as_ref().is_some_and(is_failure) {
            return Ok(());
        }
        (
            MemoryKind::Procedural,
            format!("Command recovered: {}", clip(&shown, 50)),
            format!("Previously failing command `{shown}` now passes."),
            "command-recovery",
        )
    } else {
        let last_line = tail
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .map_or_else(|| "no output".to_string(), |l| clip(l.trim(), 500));
        store.hot_cache_set(
            scope,
            &cache_key,
            &clip(
                &format!(
                    "`{}` failed (exit {exit_code}): {last_line}",
                    clip(&shown, 100)
                ),
                500,
            ),
            Vec::new(),
        )?;
        let content =
            format!("Command `{shown}` exited with code {exit_code}. Last output: {last_line}");
        if previous.as_ref().is_some_and(|m| m.content == content) {
            return Ok(());
        }
        (
            MemoryKind::Negative,
            format!("Command failed: {}", clip(&shown, 50)),
            content,
            "command-failure",
        )
    };

    store.remember_authorized(
        CreateMemoryRequest {
            kind,
            scope: scope.clone(),
            title: Some(title),
            content,
            status: None,
            provenance: Provenance {
                source_kind: SourceKind::ToolObserved,
                agent: Some(AgentIdentity::new("brain-wrap")),
                session_id: None,
                event_id: None,
                repository_id: scope.repository_id().cloned(),
                commit: project.head_commit.clone(),
                recorded_at: Utc::now(),
            },
            evidence: Vec::new(),
            tags: vec!["auto-captured".into(), outcome_tag.into(), command_tag],
            importance: Importance::Normal,
            confidence: None,
            valid_from: None,
            valid_until: None,
            supersedes: previous.map(|m| m.id),
        },
        scope,
    )?;
    Ok(())
}

fn is_failure(memory: &Memory) -> bool {
    memory.tags.iter().any(|t| t == "command-failure")
}

fn previous_outcome(
    store: &BrainStore,
    scope: &MemoryScope,
    command_tag: &str,
) -> Result<Option<Memory>> {
    let mut query = SearchQuery::new("", scope.clone());
    query.tags = vec![command_tag.to_string()];
    Ok(search_memories(store, &query)?
        .hits
        .into_iter()
        .map(|h| h.memory)
        .filter(|m| m.scope == *scope)
        .max_by_key(|m| m.updated_at))
}
