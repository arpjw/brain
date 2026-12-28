mod integrations;
mod ui;
mod wrap;

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use brain_core::{
    AgentIdentity, BrainConfig, BrainError, CheckpointId, ConflictId, ConflictStatus,
    CreateCheckpointRequest, CreateHandoffRequest, CreateMemoryRequest, EventKind, Importance,
    IngestEventRequest, MemoryId, MemoryKind, MemoryScope, MemoryStatus, ProjectIdentity,
    Provenance, RepositoryId, Result, ReviseMemoryRequest, SessionId, SourceKind,
};
use brain_daemon::{DaemonClient, DaemonConfig, run_foreground};
use brain_embeddings::{Embedder, LocalHashEmbedder, index_memory, reindex_all};
use brain_mcp::{McpServer, McpServerConfig};
use brain_retrieval::{
    ContextRequest, HybridSearchOptions, SearchQuery, analyze_consolidation, assemble_context,
    search_memories, search_memories_hybrid,
};
use brain_store::{BrainStore, ExportFormat, export_memories, import_memories, install_git_hooks};
use chrono::Utc;
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use serde_json::{Value, json};

use crate::integrations::{
    claude_file_content, compatibility_matrix, disconnect_json_config, generate_config_snippet,
    is_claude, is_claude_settings, write_config_file,
};

#[derive(Debug, Parser)]
#[command(
    name = "brain",
    version,
    about = "One memory. Any agent. Local-first cross-agent persistent memory runtime."
)]
struct Cli {
    /// Override data directory (or set BRAIN_DATA_DIR).
    #[arg(long, global = true, env = "BRAIN_DATA_DIR")]
    data_dir: Option<PathBuf>,

    /// Path to TOML configuration file (or set BRAIN_CONFIG).
    #[arg(long, global = true, env = "BRAIN_CONFIG")]
    config: Option<PathBuf>,

    /// Working directory for Git project detection (defaults to current dir).
    #[arg(long, global = true)]
    cwd: Option<PathBuf>,

    /// Emit machine-readable JSON output.
    #[arg(long, global = true)]
    json: bool,

    /// Suppress non-essential human output.
    #[arg(short, long, global = true)]
    quiet: bool,

    #[command(subcommand)]
    command: Box<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Initialize local brain storage and register the current project.
    Init,
    /// Show storage status and memory counts for the current scope.
    Status {
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// Run SQLite integrity, WAL, and FTS5 consistency diagnostics (pass --repair to rebuild FTS5).
    Doctor {
        #[arg(long)]
        repair: bool,
    },
    /// Show the effective brain configuration.
    Config,
    /// Persist a new structured memory.
    Remember {
        /// Memory content.
        content: String,
        #[arg(long, default_value = "semantic")]
        kind: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value = "normal")]
        importance: String,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long)]
        supersedes: Option<String>,
        /// Repository file this memory depends on; `brain stale` flags the memory when it changes.
        #[arg(long = "file")]
        files: Vec<String>,
        #[arg(long, default_value = "user_declared")]
        source: String,
        #[arg(long, default_value = "cli")]
        harness: String,
    },
    /// Recall relevant memories for a query (alias: search).
    #[command(alias = "search")]
    Recall {
        query: String,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long = "kind")]
        kinds: Vec<String>,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long)]
        include_historical: bool,
        #[arg(long)]
        hybrid: bool,
        #[arg(long)]
        expand_links: bool,
        #[arg(long = "file")]
        files: Vec<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
    /// Assemble a compact, token-budgeted context package for an agent.
    Context {
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long = "file")]
        files: Vec<String>,
        #[arg(long)]
        budget: Option<usize>,
    },
    /// Create or list task checkpoints.
    Checkpoint {
        #[arg(long)]
        objective: Option<String>,
        #[arg(long, default_value = "in_progress")]
        status: String,
        #[arg(long = "completed")]
        completed: Vec<String>,
        #[arg(long = "remaining")]
        remaining: Vec<String>,
        #[arg(long = "blocker")]
        blockers: Vec<String>,
        #[arg(long = "file")]
        files: Vec<String>,
        #[arg(long = "decision")]
        decisions: Vec<String>,
        #[arg(long = "failed-attempt")]
        failed_attempts: Vec<String>,
        #[arg(long)]
        next_action: Option<String>,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value = "cli")]
        harness: String,
        #[arg(long)]
        list: bool,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Create or inspect cross-agent handoff packages.
    Handoff {
        #[arg(long)]
        summary: Option<String>,
        #[arg(long)]
        to_harness: Option<String>,
        #[arg(long)]
        checkpoint_id: Option<String>,
        #[arg(long = "warning")]
        warnings: Vec<String>,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value = "cli")]
        harness: String,
    },
    /// Inspect revision history for a memory or list recent memories.
    History {
        memory_id: Option<String>,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        include_historical: bool,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Revise an existing memory with optional optimistic revision checking.
    Revise {
        memory_id: String,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        content: Option<String>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        expected_revision: Option<u64>,
        #[arg(long)]
        reason: Option<String>,
    },
    /// List, record, or resolve memory contradictions.
    Conflicts {
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        record_a: Option<String>,
        #[arg(long)]
        record_b: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        resolve: Option<String>,
        #[arg(long)]
        dismiss: Option<String>,
    },
    /// Forget a memory (logical retraction by default; --purge --force removes row from SQLite).
    Forget {
        memory_id: String,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        purge: bool,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Expire memories past valid_until or past the Working memory TTL in the current scope.
    Sweep {
        #[arg(long)]
        scope: Option<String>,
        /// Sweep every project in the database.
        #[arg(long, conflicts_with = "scope")]
        all: bool,
        #[arg(long, default_value_t = 168)]
        working_ttl_hours: u64,
    },
    /// Move memories saved under another repository ID to this project (e.g. after changing remotes).
    Adopt {
        /// Repository ID to move, as printed by `brain init`.
        repository_id: String,
    },
    /// Move lasting memories from a branch to the repository so every branch can see them.
    Promote {
        /// Source branch (defaults to the current one).
        #[arg(long)]
        branch: Option<String>,
        /// Show how many memories would move without changing anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// Create a directed link between two memories (e.g. 'implies', 'depends_on').
    Link {
        from_id: String,
        to_id: String,
        #[arg(long, default_value = "related_to")]
        relation: String,
        #[arg(long)]
        scope: Option<String>,
    },
    /// Recompute local offline embeddings for all current memories.
    ReindexEmbeddings,
    /// Analyze current scope for semantic near-duplicates and contradiction candidates.
    Consolidate {
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value_t = 0.80)]
        threshold: f32,
    },
    /// Manage the optional local Unix-socket IPC daemon (braind).
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// Generate shell completions for bash, zsh, fish, or powershell.
    Completions { shell: Shell },
    /// Export memories in JSON, JSONL, or Markdown format.
    Export {
        #[arg(long, default_value = "jsonl")]
        format: String,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        include_historical: bool,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Validate and import memories from JSON or JSONL within the authorized scope.
    Import {
        file: PathBuf,
        #[arg(long, default_value = "jsonl")]
        format: String,
        #[arg(long)]
        scope: Option<String>,
    },
    /// Ingest a normalized event or harness hook payload from stdin or --file.
    Ingest {
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long, default_value = "normalized")]
        format: String,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        idempotency_key: Option<String>,
    },
    /// Generate safe MCP/hook configuration for an agent harness (dry-run by default).
    Connect {
        harness: String,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        brain_bin: Option<String>,
    },
    /// Remove the brain entry from a target harness configuration file.
    Disconnect {
        harness: String,
        #[arg(long)]
        target: Option<PathBuf>,
    },
    /// Print supported harness compatibility matrix.
    Integrations,
    /// Query and inspect the immutable L2 event log and L1 session index (Bitter-Lesson closed-loop retrieval).
    Log {
        #[command(subcommand)]
        action: LogAction,
    },
    /// Manage the L0 hot cache (zero-hop materialized views with L2 event provenance).
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },
    /// Detect memories whose referenced evidence files changed or were deleted in Git.
    Stale {
        #[arg(long)]
        scope: Option<String>,
        /// Automatically mark stale memories as Disputed and invalidate matching L0 cache entries.
        #[arg(long)]
        mark_disputed: bool,
    },
    /// Install non-destructive Git hooks (post-commit / post-checkout) for staleness & team sync.
    Hooks {
        #[command(subcommand)]
        action: HooksAction,
    },
    /// Explain why a file exists by joining decisions, negative knowledge, L2 events, and git log.
    Blame {
        file: String,
        #[arg(long)]
        scope: Option<String>,
    },
    /// Sync shareable repository memories via merge-friendly `.brain/team.jsonl`.
    Team {
        #[command(subcommand)]
        action: TeamAction,
    },
    /// Wrap a shell command to auto-capture negative knowledge on failure and recovery on success.
    Wrap {
        #[arg(long)]
        scope: Option<String>,
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Closed-loop "replay & verify" consolidation: fork, optimize, replay probes, and promote only if recall holds.
    Replay {
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value_t = 168)]
        working_ttl_hours: u64,
        /// Apply verified consolidation to the live store.
        #[arg(long)]
        apply: bool,
    },
    /// Launch the local-only web inspector on 127.0.0.1.
    Ui {
        #[arg(long, default_value_t = 7878)]
        port: u16,
        #[arg(long)]
        scope: Option<String>,
    },
    /// Run the Model Context Protocol (MCP) server over stdio.
    Mcp {
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value = "mcp-client")]
        harness: String,
    },
}

#[derive(Debug, Subcommand)]
enum LogAction {
    /// Inspect event kinds, observed payload fields, sequence range, and sample records.
    Describe {
        #[arg(long)]
        scope: Option<String>,
    },
    /// Full-text FTS5 search over the immutable L2 event log returning ranked snippets.
    Search {
        query: String,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Read a verbatim contiguous window of L2 events (from_seq..=to_seq).
    Read {
        from_seq: u64,
        to_seq: u64,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Execute a strictly read-only SQL SELECT/WITH query over an isolated authorized-scope sandbox.
    Query {
        sql: String,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// List past sessions with L1 episode summaries and L2 sequence bounds.
    Sessions {
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value_t = 25)]
        limit: usize,
    },
    /// Attach an L1 annotation note to a specific immutable L2 event sequence.
    Note {
        event_seq: u64,
        note: String,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long, default_value = "cli")]
        author: String,
    },
    /// List L1 event annotation notes.
    Notes {
        #[arg(long)]
        from_seq: Option<u64>,
        #[arg(long)]
        to_seq: Option<u64>,
        #[arg(long)]
        scope: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum CacheAction {
    /// List L0 hot cache entries in the authorized scope.
    List {
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        include_invalidated: bool,
    },
    /// Materialize or update an L0 hot cache entry with L2 event-sequence references.
    Set {
        key: String,
        value: String,
        #[arg(long = "ref-seq")]
        source_event_seqs: Vec<u64>,
        #[arg(long)]
        scope: Option<String>,
    },
    /// Invalidate an L0 hot cache entry (optionally citing the contradicting L2 event seq).
    Invalidate {
        key: String,
        #[arg(long)]
        by_seq: Option<u64>,
        #[arg(long)]
        scope: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum HooksAction {
    /// Install post-commit and post-checkout hooks without clobbering existing hooks.
    Install {
        #[arg(long, default_value = "brain")]
        brain_bin: String,
    },
}

#[derive(Debug, Subcommand)]
enum TeamAction {
    /// Export shareable repository memories to `.brain/team.jsonl`.
    Push,
    /// Idempotently import `.brain/team.jsonl` into the local store.
    Pull,
    /// Show local shareable vs. `.brain/team.jsonl` counts.
    Status,
}

#[derive(Debug, Subcommand)]
enum DaemonAction {
    /// Start the local IPC daemon in the foreground.
    Start,
    /// Ping a running local daemon.
    Ping,
    /// Query status from a running local daemon.
    Status,
    /// Request graceful shutdown of a running local daemon.
    Stop,
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    // Windows defaults to a 1 MiB main-thread stack, which unoptimized debug builds
    // of clap's derived Parser + CLI dispatch can exceed; run both on an 8 MiB thread.
    let outcome = std::thread::Builder::new()
        .name("brain-main".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let cli = Cli::parse();
            run(cli)
        })
        .expect("failed to spawn main worker thread")
        .join()
        .expect("main worker thread panicked");
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let cfg = BrainConfig::load(cli.config.as_deref(), cli.data_dir.as_deref())?;
    let cwd = match cli.cwd {
        Some(p) => p,
        None => std::env::current_dir()?,
    };
    let project = ProjectIdentity::detect(&cwd);
    let db_path = cfg.database_path();

    let announce_identities = matches!(*cli.command, Commands::Init | Commands::Status { .. });

    let open_store = || -> Result<BrainStore> {
        let mut store = BrainStore::open_with_options(
            &db_path,
            cfg.storage.busy_timeout_ms,
            cfg.privacy.redact_secrets,
        )?;
        let reconciled = store.reconcile_project(&project)?;
        if !cli.quiet {
            for old in &reconciled.migrated_from {
                eprintln!(
                    "note: this repository's identity changed; moved its memories from {old} to {}",
                    project.repository_id
                );
            }
            if announce_identities {
                for old in &reconciled.other_identities {
                    eprintln!(
                        "note: this directory was previously recorded as {old}; if it is the same project, run `brain adopt {old}`"
                    );
                }
            }
        }
        Ok(store)
    };

    let resolve_scope = |spec: Option<&str>, prefer_repo: bool| -> Result<MemoryScope> {
        if let Some(s) = spec {
            MemoryScope::parse_cli(s, Some(&project.repository_id), project.branch.as_deref())
        } else if prefer_repo {
            Ok(project.repository_scope())
        } else {
            Ok(project.active_scope())
        }
    };

    match *cli.command {
        Commands::Init => {
            let store = open_store()?;
            let summary = store.status_summary(Some(&project.active_scope()))?;
            if cli.json {
                print_json(&json!({
                    "initialized": true,
                    "database_path": db_path,
                    "project": project,
                    "status": summary
                }))?;
            } else if !cli.quiet {
                println!("Initialized brain database at {}", db_path.display());
                println!(
                    "Detected project: {} (git={}, branch={})",
                    project.repository_id,
                    project.is_git,
                    project.branch.as_deref().unwrap_or("none")
                );
            }
        }
        Commands::Status { scope, all } => {
            let store = open_store()?;
            let target = if all {
                None
            } else {
                Some(resolve_scope(scope.as_deref(), false)?)
            };
            let summary = store.status_summary(target.as_ref())?;
            if cli.json {
                print_json(&json!({
                    "project": project,
                    "scope": target,
                    "status": summary
                }))?;
            } else {
                println!("Database: {}", db_path.display());
                println!(
                    "Scope: {}",
                    target
                        .as_ref()
                        .map_or_else(|| "all".to_string(), MemoryScope::canonical_key)
                );
                println!(
                    "Memories: {} current, {} historical ({} total)",
                    summary.current_memories, summary.historical_memories, summary.total_memories
                );
                println!(
                    "Checkpoints: {} | Handoffs: {} | Open conflicts: {} | Events: {}",
                    summary.checkpoints, summary.handoffs, summary.open_conflicts, summary.events
                );
            }
        }
        Commands::Doctor { repair } => {
            let mut store = open_store()?;
            if repair {
                let reindexed = store.repair_fts()?;
                if !cli.json && !cli.quiet {
                    println!("Rebuilt FTS5 index ({reindexed} current memories indexed).");
                }
            }
            let report = store.doctor()?;
            if cli.json {
                print_json(&report)?;
            } else {
                println!(
                    "Doctor: {} (integrity={}, journal_mode={}, fk={}, schema=v{}, fts_sync={})",
                    if report.ok { "OK" } else { "ISSUES_FOUND" },
                    report.integrity_check,
                    report.journal_mode,
                    report.foreign_keys,
                    report.schema_version,
                    report.fts_in_sync
                );
                for note in &report.notes {
                    println!("  - {note}");
                }
            }
            if !report.ok {
                return Err(BrainError::Storage("brain doctor reported issues".into()));
            }
        }
        Commands::Config => {
            if cli.json {
                print_json(&cfg)?;
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&cfg)
                        .map_err(|e| BrainError::Serialization(e.to_string()))?
                );
            }
        }
        Commands::Remember {
            content,
            kind,
            title,
            scope,
            importance,
            tags,
            supersedes,
            files,
            source,
            harness,
        } => {
            let mut store = open_store()?;
            let evidence = files
                .iter()
                .map(|f| project.file_evidence(&cwd, f))
                .collect::<Result<Vec<_>>>()?;
            let parsed_scope = resolve_scope(scope.as_deref(), true)?;
            let parsed_kind: MemoryKind = kind.parse()?;
            let parsed_imp: Importance = importance.parse()?;
            let parsed_src: SourceKind = source.parse()?;
            let parsed_sup = supersedes.as_deref().map(MemoryId::parse).transpose()?;

            let provenance = Provenance {
                source_kind: parsed_src,
                agent: Some(AgentIdentity::new(harness)),
                session_id: None,
                event_id: None,
                repository_id: parsed_scope.repository_id().cloned(),
                commit: project.head_commit.clone(),
                recorded_at: Utc::now(),
            };

            let outcome = store.remember_authorized(
                CreateMemoryRequest {
                    kind: parsed_kind,
                    scope: parsed_scope,
                    title,
                    content,
                    status: None,
                    provenance,
                    evidence,
                    tags,
                    importance: parsed_imp,
                    confidence: None,
                    valid_from: None,
                    valid_until: None,
                    supersedes: parsed_sup,
                },
                &project.active_scope(),
            )?;
            let _ = index_memory(&store, &LocalHashEmbedder::default(), &outcome.memory);

            if cli.json {
                print_json(&outcome)?;
            } else if !cli.quiet {
                let verb = if outcome.deduplicated {
                    "Deduplicated existing"
                } else {
                    "Stored"
                };
                println!(
                    "{verb} {} memory {} [scope={}, status={}]",
                    outcome.memory.kind,
                    outcome.memory.id,
                    outcome.memory.scope.canonical_key(),
                    outcome.memory.status
                );
                if outcome.redactions_applied > 0 {
                    eprintln!(
                        "note: redacted {} sensitive token(s) before persistence",
                        outcome.redactions_applied
                    );
                }
            }
        }
        Commands::Recall {
            query,
            scope,
            kinds,
            tags,
            include_historical,
            hybrid,
            expand_links,
            files,
            limit,
            offset,
        } => {
            let store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            let parsed_kinds = kinds
                .iter()
                .map(|k| k.parse::<MemoryKind>())
                .collect::<Result<Vec<_>>>()?;

            let sq = SearchQuery {
                query,
                authorized_scope: parsed_scope,
                kinds: parsed_kinds,
                statuses: Vec::new(),
                tags,
                include_historical,
                since: None,
                until: None,
                limit,
                offset,
            };
            let resp = if hybrid || expand_links || !files.is_empty() {
                let embedder = LocalHashEmbedder::default();
                search_memories_hybrid(
                    &store,
                    &sq,
                    &embedder,
                    &HybridSearchOptions {
                        relevant_files: files,
                        expand_links,
                        record_access: true,
                        ..HybridSearchOptions::default()
                    },
                )?
            } else {
                search_memories(&store, &sq)?
            };

            if cli.json {
                print_json(&resp)?;
            } else if resp.hits.is_empty() {
                if !cli.quiet {
                    println!("No matching memories found.");
                }
            } else {
                for hit in &resp.hits {
                    let m = &hit.memory;
                    let title = m
                        .title
                        .as_deref()
                        .map(|t| format!("{t}: "))
                        .unwrap_or_default();
                    println!(
                        "[{}] ({}:{}|score={:.2}) {}{} [scope={}]",
                        m.id,
                        m.kind,
                        m.status,
                        hit.score,
                        title,
                        m.content,
                        m.scope.canonical_key()
                    );
                }
            }
        }
        Commands::Context {
            query,
            task,
            scope,
            files,
            budget,
        } => {
            let store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            let pkg = assemble_context(
                &store,
                &ContextRequest {
                    authorized_scope: parsed_scope,
                    query,
                    task,
                    relevant_files: files,
                    preferred_kinds: Vec::new(),
                    token_budget: budget.unwrap_or(cfg.retrieval.default_context_budget),
                    include_checkpoint: true,
                    include_handoff: true,
                },
            )?;
            if cli.json {
                print_json(&pkg)?;
            } else {
                print!("{}", pkg.rendered_text);
            }
        }
        Commands::Checkpoint {
            objective,
            status,
            completed,
            remaining,
            blockers,
            files,
            decisions,
            failed_attempts,
            next_action,
            scope,
            harness,
            list,
            limit,
        } => {
            let store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            let obj_opt = if list { None } else { objective };
            if let Some(obj) = obj_opt {
                let chk = store.create_checkpoint(CreateCheckpointRequest {
                    task_id: None,
                    session_id: None,
                    scope: parsed_scope,
                    agent: AgentIdentity::new(harness),
                    objective: obj,
                    status,
                    completed,
                    remaining,
                    blockers,
                    relevant_files: files,
                    decisions,
                    failed_attempts,
                    open_questions: Vec::new(),
                    next_action,
                    associated_memories: Vec::new(),
                    evidence: Vec::new(),
                })?;
                if cli.json {
                    print_json(&chk)?;
                } else if !cli.quiet {
                    println!("Created checkpoint {} [scope={}]", chk.id, chk.scope);
                }
            } else {
                let items = store.list_checkpoints(&parsed_scope, limit)?;
                if cli.json {
                    print_json(&items)?;
                } else if items.is_empty() {
                    println!("No checkpoints found.");
                } else {
                    for chk in items {
                        println!(
                            "[{}] ({}) {} [from={}, at={}]",
                            chk.id,
                            chk.status,
                            chk.objective,
                            chk.agent.harness,
                            chk.created_at.to_rfc3339()
                        );
                    }
                }
            }
        }
        Commands::Handoff {
            summary,
            to_harness,
            checkpoint_id,
            warnings,
            scope,
            harness,
        } => {
            let store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            if let Some(summary_text) = summary {
                let chk_id = checkpoint_id
                    .as_deref()
                    .map(CheckpointId::parse)
                    .transpose()?;
                let hnd = store.create_handoff(CreateHandoffRequest {
                    scope: parsed_scope,
                    from_agent: AgentIdentity::new(harness),
                    to_harness,
                    checkpoint_id: chk_id,
                    summary: summary_text,
                    memory_ids: Vec::new(),
                    warnings,
                })?;
                if cli.json {
                    print_json(&hnd)?;
                } else if !cli.quiet {
                    println!("Created handoff {} [scope={}]", hnd.id, hnd.scope);
                }
            } else {
                let items = store.list_handoffs(&parsed_scope, 5)?;
                if cli.json {
                    print_json(&items)?;
                } else if items.is_empty() {
                    println!("No handoffs found.");
                } else {
                    for h in items {
                        println!(
                            "[{}] from={} to={} — {}",
                            h.id,
                            h.from_agent.harness,
                            h.to_harness.as_deref().unwrap_or("any"),
                            h.summary
                        );
                    }
                }
            }
        }
        Commands::History {
            memory_id,
            scope,
            include_historical,
            limit,
        } => {
            let store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            if let Some(id_str) = memory_id {
                let id = MemoryId::parse(id_str)?;
                let _ = store.get_memory_scoped(&id, &parsed_scope)?;
                let revs = store.memory_history(&id)?;
                if cli.json {
                    print_json(&revs)?;
                } else {
                    for rev in revs {
                        println!(
                            "rev {} [{}] ({}) — {}",
                            rev.revision,
                            rev.status,
                            rev.recorded_at.to_rfc3339(),
                            rev.content
                        );
                    }
                }
            } else {
                let mems = store.list_memories(&parsed_scope, include_historical, limit, 0)?;
                if cli.json {
                    print_json(&mems)?;
                } else {
                    for m in mems {
                        println!(
                            "[{}] rev={} ({}:{}) {}",
                            m.id, m.revision, m.kind, m.status, m.content
                        );
                    }
                }
            }
        }
        Commands::Revise {
            memory_id,
            scope,
            content,
            title,
            status,
            expected_revision,
            reason,
        } => {
            let mut store = open_store()?;
            let id = MemoryId::parse(memory_id)?;
            let parsed_status = status
                .as_deref()
                .map(str::parse::<MemoryStatus>)
                .transpose()?;
            let _ = store.get_memory_scoped(&id, &resolve_scope(scope.as_deref(), false)?)?;
            let updated = store.revise_memory(ReviseMemoryRequest {
                memory_id: id,
                expected_revision,
                title,
                content,
                status: parsed_status,
                tags: None,
                importance: None,
                reason,
            })?;
            // Confirming a memory means its files were re-checked at the current commit.
            if matches!(
                parsed_status,
                Some(MemoryStatus::Active | MemoryStatus::Verified)
            ) && let Some(commit) = &project.head_commit
            {
                store.set_provenance_commit(&updated.id, commit)?;
            }
            if cli.json {
                print_json(&updated)?;
            } else if !cli.quiet {
                println!(
                    "Revised {} to rev {} [status={}]",
                    updated.id, updated.revision, updated.status
                );
            }
        }
        Commands::Conflicts {
            scope,
            all,
            record_a,
            record_b,
            description,
            resolve,
            dismiss,
        } => {
            let mut store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            if let (Some(a), Some(b)) = (record_a, record_b) {
                let (a, b) = (MemoryId::parse(a)?, MemoryId::parse(b)?);
                store.get_memory_scoped(&a, &parsed_scope)?;
                store.get_memory_scoped(&b, &parsed_scope)?;
                let conflict = store.record_conflict(
                    &a,
                    &b,
                    description.unwrap_or_else(|| "recorded contradiction".into()),
                )?;
                if cli.json {
                    print_json(&conflict)?;
                } else if !cli.quiet {
                    println!("Recorded conflict {}", conflict.id);
                }
            } else if let Some(cid) = resolve {
                store.resolve_conflict_scoped(
                    &ConflictId::parse(cid)?,
                    &parsed_scope,
                    ConflictStatus::Resolved,
                )?;
                if cli.json {
                    print_json(&json!({ "resolved": true }))?;
                } else if !cli.quiet {
                    println!("Resolved conflict.");
                }
            } else if let Some(cid) = dismiss {
                store.resolve_conflict_scoped(
                    &ConflictId::parse(cid)?,
                    &parsed_scope,
                    ConflictStatus::Dismissed,
                )?;
                if cli.json {
                    print_json(&json!({ "dismissed": true }))?;
                } else if !cli.quiet {
                    println!("Dismissed conflict.");
                }
            } else {
                let items = store.list_conflicts(&parsed_scope, !all)?;
                if cli.json {
                    print_json(&items)?;
                } else if items.is_empty() {
                    println!("No conflicts found.");
                } else {
                    for c in items {
                        println!(
                            "[{}] ({:?}) {} vs {} — {}",
                            c.id, c.status, c.memory_a, c.memory_b, c.description
                        );
                    }
                }
            }
        }
        Commands::Forget {
            memory_id,
            scope,
            purge,
            force,
            reason,
        } => {
            if purge && !force {
                return Err(BrainError::Validation(
                    "physical --purge requires explicit --force confirmation".into(),
                ));
            }
            let mut store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            let id = MemoryId::parse(memory_id)?;
            store.forget_memory(&id, &parsed_scope, purge, reason.as_deref())?;
            if cli.json {
                print_json(&json!({ "id": id, "purged": purge }))?;
            } else if !cli.quiet {
                let action = if purge { "Purged" } else { "Retracted" };
                println!("{action} memory {id}");
            }
        }
        Commands::Adopt { repository_id } => {
            let mut store = open_store()?;
            let from = RepositoryId::parse(repository_id)?;
            let moved = store.adopt_repository(&from, &project)?;
            if cli.json {
                print_json(&json!({ "from": from, "to": project.repository_id, "moved": moved }))?;
            } else if !cli.quiet {
                println!(
                    "Moved {moved} records from {from} to {}",
                    project.repository_id
                );
            }
        }
        Commands::Promote { branch, dry_run } => {
            let mut store = open_store()?;
            let branch = branch.or_else(|| project.branch.clone()).ok_or_else(|| {
                BrainError::Validation("no current branch; pass --branch <name>".into())
            })?;
            let ids = store.promote_branch_memories(&project.repository_id, &branch, dry_run)?;
            if cli.json {
                print_json(&json!({ "branch": branch, "dry_run": dry_run, "promoted": ids }))?;
            } else if !cli.quiet {
                let verb = if dry_run { "Would promote" } else { "Promoted" };
                println!("{verb} {} memories from branch '{branch}'", ids.len());
            }
        }
        Commands::Sweep {
            scope,
            all,
            working_ttl_hours,
        } => {
            let mut store = open_store()?;
            let report = if all {
                store.sweep_expired(working_ttl_hours)?
            } else {
                store.sweep_expired_scoped(
                    &resolve_scope(scope.as_deref(), false)?,
                    working_ttl_hours,
                )?
            };
            if cli.json {
                print_json(&report)?;
            } else if !cli.quiet {
                println!(
                    "Expired {} memories ({} valid_until, {} working TTL)",
                    report.total_expired, report.expired_valid_until, report.expired_working_ttl
                );
            }
        }
        Commands::Link {
            from_id,
            to_id,
            relation,
            scope,
        } => {
            let store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            let link = store.link_memories(
                &MemoryId::parse(from_id)?,
                &MemoryId::parse(to_id)?,
                &relation,
                &parsed_scope,
            )?;
            if cli.json {
                print_json(&link)?;
            } else if !cli.quiet {
                println!(
                    "Linked {} -[{}]-> {}",
                    link.from_id, link.relation, link.to_id
                );
            }
        }
        Commands::ReindexEmbeddings => {
            let store = open_store()?;
            let embedder = LocalHashEmbedder::default();
            let count = reindex_all(&store, &embedder)?;
            if cli.json {
                print_json(&json!({ "reindexed": count, "model": embedder.model_id() }))?;
            } else if !cli.quiet {
                println!(
                    "Indexed local embeddings ({}) for {count} memories.",
                    embedder.model_id()
                );
            }
        }
        Commands::Consolidate { scope, threshold } => {
            let store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            let embedder = LocalHashEmbedder::default();
            let report = analyze_consolidation(&store, &parsed_scope, &embedder, threshold)?;
            if cli.json {
                print_json(&report)?;
            } else {
                println!(
                    "Scanned {} memories: {} near-duplicate pair(s), {} contradiction candidate(s)",
                    report.memories_scanned,
                    report.near_duplicates.len(),
                    report.contradiction_candidates.len()
                );
            }
        }
        Commands::Daemon { action } => {
            let dcfg = DaemonConfig::default_for_data_dir(&cfg.resolved_data_dir());
            let client = DaemonClient::new(&dcfg.socket_path);
            match action {
                DaemonAction::Start => {
                    if !cli.quiet {
                        eprintln!(
                            "Starting braind on {} (db={})",
                            dcfg.socket_path.display(),
                            dcfg.db_path.display()
                        );
                    }
                    run_foreground(dcfg)?;
                }
                DaemonAction::Ping => {
                    let res = client.ping()?;
                    if cli.json {
                        print_json(&res)?;
                    } else {
                        println!(
                            "braind is running ({})",
                            res["version"].as_str().unwrap_or("ok")
                        );
                    }
                }
                DaemonAction::Status => {
                    let res = client.status()?;
                    print_json(&res)?;
                }
                DaemonAction::Stop => {
                    let res = client.shutdown()?;
                    if cli.json {
                        print_json(&res)?;
                    } else if !cli.quiet {
                        println!("Requested braind shutdown.");
                    }
                }
            }
        }
        Commands::Completions { shell } => {
            let mut cmd = Cli::command();
            clap_complete::generate(shell, &mut cmd, "brain", &mut io::stdout());
        }
        Commands::Log { action } => {
            let store = open_store()?;
            match action {
                LogAction::Describe { scope } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let desc = store.describe_events(&s)?;
                    print_json(&desc)?;
                }
                LogAction::Search {
                    query,
                    scope,
                    limit,
                } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let hits = store.search_events(&s, &query, limit)?;
                    if cli.json {
                        print_json(&hits)?;
                    } else if hits.is_empty() {
                        println!("No matching events found.");
                    } else {
                        for h in hits {
                            println!(
                                "[seq {} | {} | {}] {}",
                                h.seq,
                                h.kind,
                                h.session_id.as_deref().unwrap_or("unscoped"),
                                h.snippet
                            );
                        }
                    }
                }
                LogAction::Read {
                    from_seq,
                    to_seq,
                    session,
                    scope,
                    limit,
                } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let records =
                        store.read_event_window(&s, from_seq, to_seq, session.as_deref(), limit)?;
                    print_json(&records)?;
                }
                LogAction::Query { sql, scope, limit } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let res = store.query_events_readonly(&s, &sql, limit)?;
                    print_json(&res)?;
                }
                LogAction::Sessions { scope, limit } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let sessions = store.list_sessions(&s, None, None, limit)?;
                    print_json(&sessions)?;
                }
                LogAction::Note {
                    event_seq,
                    note,
                    scope,
                    author,
                } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let created = store.attach_event_note(&s, event_seq, &note, &author)?;
                    print_json(&created)?;
                }
                LogAction::Notes {
                    from_seq,
                    to_seq,
                    scope,
                } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let notes = store.list_event_notes(&s, from_seq, to_seq, 100)?;
                    print_json(&notes)?;
                }
            }
        }
        Commands::Cache { action } => {
            let store = open_store()?;
            match action {
                CacheAction::List {
                    scope,
                    include_invalidated,
                } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let entries = store.hot_cache_list(&s, include_invalidated, 50)?;
                    print_json(&entries)?;
                }
                CacheAction::Set {
                    key,
                    value,
                    source_event_seqs,
                    scope,
                } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let entry = store.hot_cache_set(&s, &key, &value, source_event_seqs)?;
                    print_json(&entry)?;
                }
                CacheAction::Invalidate { key, by_seq, scope } => {
                    let s = resolve_scope(scope.as_deref(), false)?;
                    let changed = store.hot_cache_invalidate(&s, &key, by_seq)?;
                    print_json(&json!({ "invalidated": changed, "key": key }))?;
                }
            }
        }
        Commands::Stale {
            scope,
            mark_disputed,
        } => {
            let mut store = open_store()?;
            let s = resolve_scope(scope.as_deref(), false)?;
            let rep = store.check_git_staleness(&s, &project.root_path, mark_disputed)?;
            if cli.json {
                print_json(&rep)?;
            } else if !cli.quiet {
                println!(
                    "Checked {} memories: {} stale ({} marked disputed, {} L0 cache invalidated).",
                    rep.memories_checked,
                    rep.stale_count,
                    rep.marked_disputed,
                    rep.cache_entries_invalidated
                );
                for item in rep.items {
                    println!(
                        "  - [{}] {} ({}): {}",
                        item.kind,
                        item.title.as_deref().unwrap_or(item.memory_id.as_str()),
                        item.memory_id,
                        item.reason
                    );
                }
            }
        }
        Commands::Hooks { action } => match action {
            HooksAction::Install { brain_bin } => {
                let paths = install_git_hooks(&project.root_path, &brain_bin)?;
                if cli.json {
                    print_json(&json!({ "installed_hooks": paths }))?;
                } else if !cli.quiet {
                    for p in paths {
                        println!("Installed Git hook: {}", p.display());
                    }
                }
            }
        },
        Commands::Blame { file, scope } => {
            let store = open_store()?;
            let s = resolve_scope(scope.as_deref(), false)?;
            let rep = store.blame_file(&s, &project.root_path, &file)?;
            if cli.json {
                print_json(&rep)?;
            } else {
                println!("brain blame: {}", rep.file);
                if !rep.decisions.is_empty() {
                    println!("\nDecisions ({}):", rep.decisions.len());
                    for d in &rep.decisions {
                        println!(
                            "  - {}: {}",
                            d.title.as_deref().unwrap_or(d.id.as_str()),
                            d.content
                        );
                    }
                }
                if !rep.negative_knowledge.is_empty() {
                    println!(
                        "\nNegative knowledge / prior failures ({}):",
                        rep.negative_knowledge.len()
                    );
                    for n in &rep.negative_knowledge {
                        println!(
                            "  - {}: {}",
                            n.title.as_deref().unwrap_or(n.id.as_str()),
                            n.content
                        );
                    }
                }
                if !rep.recent_commits.is_empty() {
                    println!("\nRecent Git commits ({}):", rep.recent_commits.len());
                    for c in &rep.recent_commits {
                        let linked = if c.linked_memory_ids.is_empty() {
                            String::new()
                        } else {
                            format!(" [brain memories: {}]", c.linked_memory_ids.len())
                        };
                        println!(
                            "  - {} ({}) {}{}",
                            &c.commit[..c.commit.len().min(8)],
                            c.author,
                            c.subject,
                            linked
                        );
                    }
                }
            }
        }
        Commands::Team { action } => {
            let mut store = open_store()?;
            let repo_scope = project.repository_scope();
            let skipped_label = match action {
                TeamAction::Push => "kept from file",
                _ => "skipped",
            };
            let rep = match action {
                TeamAction::Push => store.team_push(&repo_scope, &project.root_path)?,
                TeamAction::Pull => store.team_pull(&repo_scope, &project.root_path)?,
                TeamAction::Status => store.team_status(&repo_scope, &project.root_path)?,
            };
            if cli.json {
                print_json(&rep)?;
            } else if !cli.quiet {
                println!(
                    "Team file: {} (local shareable: {}, file records: {}, synced: {}, {skipped_label}: {})",
                    rep.file_path.display(),
                    rep.local_shareable_count,
                    rep.file_record_count,
                    rep.exported_or_imported,
                    rep.skipped
                );
            }
        }
        Commands::Wrap { scope, command } => {
            // The command always runs and its exit code always wins; memory is best effort.
            let run = wrap::run_command(&command, &cwd)?;
            let recorded = resolve_scope(scope.as_deref(), false).and_then(|s| {
                let mut store = open_store()?;
                wrap::record_run(&mut store, &s, &project, &cwd, &command, &run)
            });
            if let Err(err) = recorded {
                eprintln!("brain wrap: could not record this run: {err}");
            }
            if run.exit_code != 0 {
                std::process::exit(run.exit_code);
            }
        }
        Commands::Replay {
            scope,
            working_ttl_hours,
            apply,
        } => {
            let mut store = open_store()?;
            let s = resolve_scope(scope.as_deref(), false)?;
            let rep = store.replay_consolidation(&s, working_ttl_hours, apply)?;
            if cli.json {
                print_json(&rep)?;
            } else if !cli.quiet {
                println!(
                    "Replay ({} probes): baseline={} candidate={} | L0 promotions={} L1 episodes={} expired={} | promoted={} applied={}",
                    rep.queries_replayed,
                    rep.baseline_hits,
                    rep.candidate_hits,
                    rep.zero_hop_cache_promotions,
                    rep.episodes_indexed,
                    rep.stale_expired,
                    rep.promoted,
                    rep.applied
                );
                println!("Rationale: {}", rep.rationale);
            }
        }
        Commands::Ui { port, scope } => {
            let store = open_store()?;
            let s = resolve_scope(scope.as_deref(), false)?;
            ui::serve_ui(&store, &s, port)?;
        }
        Commands::Export {
            format,
            scope,
            include_historical,
            output,
        } => {
            let store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            let fmt: ExportFormat = format.parse()?;
            let data = export_memories(&store, &parsed_scope, include_historical, fmt)?;
            if let Some(path) = output {
                std::fs::write(&path, &data)?;
                if !cli.quiet {
                    println!("Exported memories to {}", path.display());
                }
            } else {
                print!("{data}");
            }
        }
        Commands::Import {
            file,
            format,
            scope,
        } => {
            let mut store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            let fmt: ExportFormat = format.parse()?;
            let raw = std::fs::read_to_string(&file)?;
            let report = import_memories(&mut store, &raw, fmt, &parsed_scope)?;
            if cli.json {
                print_json(&report)?;
            } else if !cli.quiet {
                println!(
                    "Imported {} memories ({} deduplicated, {} redactions)",
                    report.imported, report.deduplicated, report.redactions_applied
                );
            }
        }
        Commands::Ingest {
            file,
            format,
            scope,
            idempotency_key,
        } => {
            let mut store = open_store()?;
            let parsed_scope = resolve_scope(scope.as_deref(), false)?;
            let raw = if let Some(path) = file {
                std::fs::read_to_string(path)?
            } else {
                let mut buf = String::new();
                io::stdin().read_to_string(&mut buf)?;
                buf
            };
            let req = parse_ingest_payload(&raw, &format, parsed_scope, idempotency_key)?;
            let outcome = store.ingest_event(req)?;
            if cli.json {
                print_json(&outcome)?;
            } else if !cli.quiet {
                println!(
                    "Ingested event {} (kind={}, duplicate={}, extracted={})",
                    outcome.event.id,
                    outcome.event.kind,
                    outcome.duplicate,
                    outcome.extracted_memories.len()
                );
            }
        }
        Commands::Connect {
            harness,
            output,
            brain_bin,
        } => {
            let bin = brain_bin.unwrap_or_else(|| "brain".to_string());
            let snippet = generate_config_snippet(&harness, &bin, cli.data_dir.as_deref())?;
            if let Some(target) = output {
                let claude = is_claude(&harness);
                let content = if claude {
                    claude_file_content(&snippet, &target)?
                } else {
                    snippet
                };
                write_config_file(&target, &content)?;
                if claude && !is_claude_settings(&target) && !cli.quiet {
                    eprintln!(
                        "note: for the optional lifecycle hooks, also run `brain connect claude-code --output .claude/settings.json`"
                    );
                }
                if cli.json {
                    print_json(&json!({ "harness": harness, "written_to": target }))?;
                } else if !cli.quiet {
                    println!("Wrote {harness} configuration to {}", target.display());
                }
            } else if cli.json {
                print_json(&json!({ "harness": harness, "dry_run": true, "snippet": snippet }))?;
            } else {
                print!("{snippet}");
            }
        }
        Commands::Disconnect { harness, target } => {
            if let Some(path) = target {
                let removed = disconnect_json_config(&path)?;
                if cli.json {
                    print_json(&json!({ "harness": harness, "target": path, "removed": removed }))?;
                } else if !cli.quiet {
                    println!(
                        "{}",
                        if removed {
                            format!("Removed brain entry from {}", path.display())
                        } else {
                            format!("No brain entry found in {}", path.display())
                        }
                    );
                }
            } else {
                println!(
                    "Pass --target <config-file> to remove the brain entry for {harness} without modifying global defaults."
                );
            }
        }
        Commands::Integrations => {
            let matrix = compatibility_matrix();
            if cli.json {
                print_json(&matrix)?;
            } else {
                println!("{:<14} {:<18} {:<22} CONFIG", "HARNESS", "MCP", "HOOKS");
                for row in matrix {
                    println!(
                        "{:<14} {:<18} {:<22} {}",
                        row.harness, row.mcp_status, row.lifecycle_hooks_status, row.config_format
                    );
                }
            }
        }
        Commands::Mcp { scope, harness } => {
            let store = open_store()?;
            // An explicit --scope is a fixed boundary; otherwise follow the checked-out branch.
            let follow = scope.is_none();
            let authorized_scope = resolve_scope(scope.as_deref(), false)?;
            let mut server = McpServer::new(
                store,
                McpServerConfig {
                    authorized_scope,
                    project: Some(project),
                    default_harness: harness,
                    default_context_budget: cfg.retrieval.default_context_budget,
                },
            );
            if follow {
                server = server.following(cwd);
            }
            let stdin = io::stdin();
            let stdout = io::stdout();
            server.serve_io(stdin.lock(), stdout.lock())?;
        }
    }

    Ok(())
}

fn parse_ingest_payload(
    raw: &str,
    format: &str,
    scope: MemoryScope,
    idempotency_key: Option<String>,
) -> Result<IngestEventRequest> {
    let val: Value = serde_json::from_str(raw)
        .map_err(|e| BrainError::Validation(format!("invalid JSON event payload: {e}")))?;

    match format {
        "normalized" => {
            let kind_str = val
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| BrainError::Validation("normalized event missing 'kind'".into()))?;
            let harness = val
                .get("harness")
                .and_then(Value::as_str)
                .unwrap_or("external");
            let key = idempotency_key.or_else(|| {
                val.get("idempotency_key")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            });
            let payload = val.get("payload").cloned().unwrap_or_else(|| json!({}));
            Ok(IngestEventRequest {
                kind: kind_str.parse()?,
                source: AgentIdentity::new(harness),
                session_id: val
                    .get("session_id")
                    .and_then(Value::as_str)
                    .map(SessionId::parse)
                    .transpose()?,
                scope,
                idempotency_key: key,
                timestamp: None,
                payload,
            })
        }
        "claude-hook" => {
            // Translate Claude Code hook JSON without retaining raw transcripts.
            let hook_event = val
                .get("hook_event_name")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let kind = match hook_event {
                "SessionStart" => EventKind::SessionStarted,
                "SessionEnd" => EventKind::SessionEnded,
                // Fires after every reply, not when the session ends.
                "Stop" => EventKind::Unknown("turn.completed".into()),
                "PostToolUse" => EventKind::ToolExecuted,
                other => EventKind::Unknown(format!("claude_hook.{other}")),
            };
            let tool_name = val.get("tool_name").and_then(Value::as_str);
            let session_ref = val.get("session_id").and_then(Value::as_str);
            // Only tool calls carry a unique ID. Everything else can legitimately repeat within a
            // session, so it must not be deduplicated.
            let tool_use_id = val.get("tool_use_id").and_then(Value::as_str);
            let key = idempotency_key.or_else(|| {
                session_ref
                    .zip(tool_use_id)
                    .map(|(s, id)| format!("claude:{hook_event}:{s}:{id}"))
            });
            // Strip any raw transcript path or verbose tool output to respect privacy defaults.
            let compact_payload = json!({
                "hook_event_name": hook_event,
                "tool_name": tool_name,
                "session_ref": session_ref,
            });
            Ok(IngestEventRequest {
                kind,
                source: AgentIdentity::new("claude-code"),
                session_id: session_ref.and_then(|s| SessionId::parse(s).ok()),
                scope,
                idempotency_key: key,
                timestamp: None,
                payload: compact_payload,
            })
        }
        other => Err(BrainError::Validation(format!(
            "unsupported ingest format '{other}'; expected 'normalized' or 'claude-hook'"
        ))),
    }
}

fn print_json<T: serde::Serialize>(val: &T) -> Result<()> {
    let text =
        serde_json::to_string_pretty(val).map_err(|e| BrainError::Serialization(e.to_string()))?;
    println!("{text}");
    Ok(())
}

#[allow(dead_code)]
fn _ensure_path_used(_: &Path) {}
