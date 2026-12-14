//! Phase II Product Acceptance Test:
//! Realistic two-agent, cross-process MCP engineering continuity demonstration.
//!
//! - Process 1 (Agent A, `codex`): discovers regulatory constraint, records architectural
//!   decision, tries an approach that fails with measured latency regression (logged to L2),
//!   creates a checkpoint + handoff, and terminates.
//! - Process 2 (Agent B, `antigravity`): starts fresh with zero transcript, retrieves
//!   scoped context via `brain_context`, verifies the decision + failed attempt + checkpoint,
//!   and drills down into L2 via `brain_log_search` & `brain_log_query` to recover the
//!   underlying benchmark evidence.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use brain_core::{AgentIdentity, EventKind, IngestEventRequest, MemoryScope, ProjectIdentity};
use brain_store::BrainStore;
use serde_json::{Value, json};
use tempfile::TempDir;

struct McpProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl McpProcess {
    fn spawn(bin: &str, data_dir: &std::path::Path, cwd: &std::path::Path, harness: &str) -> Self {
        let mut child = Command::new(bin)
            .arg("--data-dir")
            .arg(data_dir)
            .arg("--cwd")
            .arg(cwd)
            .args(["mcp", "--harness", harness])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn brain mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut p = Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        };
        let init = p.rpc("initialize", &json!({}));
        assert!(init.get("result").is_some(), "initialize failed: {init}");
        p
    }

    fn rpc(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let req = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        writeln!(self.stdin, "{}", serde_json::to_string(&req).unwrap()).unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(line.trim()).expect("valid JSON-RPC response")
    }

    fn call_tool(&mut self, name: &str, arguments: &Value) -> Value {
        let resp = self.rpc(
            "tools/call",
            &json!({ "name": name, "arguments": arguments }),
        );
        let result = resp.get("result").expect("tool result");
        assert_eq!(result["isError"], false, "tool {name} errored: {result}");
        let text = result["content"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).expect("tool JSON payload")
    }

    fn terminate(mut self) {
        drop(self.stdin);
        let _ = self.child.wait();
    }
}

#[test]
fn realistic_two_agent_cross_process_mcp_continuity_and_l2_evidence_drilldown() {
    // Build or locate the compiled `brain` binary in target/debug.
    let bin_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target")
        .join("debug")
        .join(if cfg!(windows) { "brain.exe" } else { "brain" });
    if !bin_path.exists() {
        let status = Command::new("cargo")
            .args(["build", "-p", "brain-cli", "--bin", "brain"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    let bin = bin_path.to_str().unwrap();

    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("brain_data");
    let repo_dir = tmp.path().join("pricing_service");
    std::fs::create_dir_all(repo_dir.join("src")).unwrap();
    std::fs::write(
        repo_dir.join("src/pricing.rs"),
        "pub fn price_bps(units: i64, bps: i64) -> i64 { units * bps }\n",
    )
    .unwrap();

    // Initialize a real Git repo so both agents share the exact Git-derived repository scope.
    for args in [
        &["init"][..],
        &["config", "user.email", "eng@example.com"],
        &["config", "user.name", "Engineer"],
        &["add", "."],
        &["commit", "-m", "initial pricing module"],
    ] {
        let ok = Command::new("git")
            .arg("-C")
            .arg(&repo_dir)
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?} failed");
    }

    // === AGENT A (Codex) SESSION ===
    {
        let mut agent_a = McpProcess::spawn(bin, &data_dir, &repo_dir, "codex");

        // 1. Discover project-specific constraint.
        agent_a.call_tool(
            "brain_remember",
            &json!({
                "kind": "semantic",
                "title": "Regulatory rounding constraint",
                "content": "Finance compliance requires half-to-even banker's rounding on all settlement totals in src/pricing.rs.",
                "importance": "high",
                "tags": ["pricing", "compliance"]
            }),
        );

        // 2. Make architectural decision.
        agent_a.call_tool(
            "brain_remember",
            &json!({
                "kind": "decision",
                "title": "Fixed-point i64 basis points (prc_bp)",
                "content": "Represent all prices as i64 basis points (prc_bp) instead of f64 to eliminate binary floating-point drift.",
                "importance": "high",
                "tags": ["pricing", "architecture"]
            }),
        );

        // 3. Record failed approach (Negative knowledge).
        agent_a.call_tool(
            "brain_remember",
            &json!({
                "kind": "negative",
                "title": "Avoid rust_decimal in hot pricing inner loop",
                "content": "Benchmarked rust_decimal::Decimal in src/pricing.rs hot path; caused a 3.8x p99 latency regression (410ns -> 1560ns). Do not re-introduce.",
                "importance": "high",
                "tags": ["pricing", "performance"]
            }),
        );

        // 4. Create task checkpoint & handoff.
        agent_a.call_tool(
            "brain_checkpoint",
            &json!({
                "objective": "Migrate src/pricing.rs from f64 to i64 prc_bp with banker's rounding",
                "status": "in_progress",
                "completed": ["Selected i64 prc_bp representation", "Benchmarked and rejected rust_decimal"],
                "remaining": ["Implement half_to_even_div_bps()", "Add property tests for settlement invariants"],
                "next_action": "Implement half_to_even_div_bps() in src/pricing.rs"
            }),
        );
        agent_a.call_tool(
            "brain_handoff",
            &json!({
                "to_harness": "antigravity",
                "summary": "i64 prc_bp chosen; rust_decimal rejected (3.8x slower). Implement half_to_even_div_bps next.",
                "warnings": ["Do not use f64 or rust_decimal in hot path"]
            }),
        );

        // Agent A terminates completely.
        agent_a.terminate();
    }

    // Record raw L2 benchmark evidence event (as emitted by a test runner / hook).
    {
        let project = ProjectIdentity::detect(&repo_dir);
        let mut store = BrainStore::open(&data_dir.join("brain.db")).unwrap();
        let scope: MemoryScope = project.active_scope();
        store
            .ingest_event(IngestEventRequest {
                kind: EventKind::TestExecuted,
                source: AgentIdentity::new("cargo-bench"),
                session_id: None,
                scope,
                idempotency_key: Some("bench-pricing-001".into()),
                timestamp: None,
                payload: json!({
                    "benchmark": "pricing_inner_loop",
                    "i64_bps_p99_ns": 410,
                    "rust_decimal_p99_ns": 1560,
                    "regression_factor": 3.8
                }),
            })
            .unwrap();
    }

    // === AGENT B (Antigravity) SESSION — brand new OS process, zero copied transcript ===
    {
        let mut agent_b = McpProcess::spawn(bin, &data_dir, &repo_dir, "antigravity");

        // 1. Assemble scoped context automatically.
        let ctx = agent_b.call_tool(
            "brain_context",
            &json!({
                "task": "Continue pricing migration in src/pricing.rs",
                "budget": 2000
            }),
        );
        let rendered = ctx["rendered_text"].as_str().unwrap();
        assert!(
            rendered.contains("prc_bp"),
            "Agent B missed architectural decision"
        );
        assert!(
            rendered.contains("rust_decimal"),
            "Agent B missed failed approach"
        );
        assert!(
            rendered.contains("half_to_even_div_bps"),
            "Agent B missed checkpoint next_action"
        );
        assert!(
            rendered.contains("banker's rounding"),
            "Agent B missed compliance constraint"
        );

        // 2. Drill down into L2 immutable event log when summary is not enough.
        let hits = agent_b.call_tool(
            "brain_log_search",
            &json!({ "query": "rust_decimal_p99_ns", "limit": 5 }),
        );
        assert!(
            !hits.as_array().unwrap().is_empty(),
            "Agent B could not recover L2 benchmark evidence"
        );

        let sql = agent_b.call_tool(
            "brain_log_query",
            &json!({
                "sql": "SELECT json_extract(payload_json, '$.rust_decimal_p99_ns') AS p99 FROM events WHERE kind = 'test.executed'",
                "max_rows": 5
            }),
        );
        assert_eq!(sql["rows"][0][0], json!(1560));

        agent_b.terminate();
    }
}
