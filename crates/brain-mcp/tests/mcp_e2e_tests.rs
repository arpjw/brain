use std::io::Cursor;

use brain_core::{MemoryScope, RepositoryId};
use brain_mcp::{McpServer, McpServerConfig};
use brain_store::BrainStore;
use serde_json::{Value, json};
use tempfile::TempDir;

fn send(server: &mut McpServer, msg: &Value) -> Value {
    let raw = serde_json::to_string(msg).unwrap();
    server.handle_raw_message(&raw).expect("expected response")
}

fn call_tool(server: &mut McpServer, id: u64, name: &str, args: &Value) -> (bool, Value) {
    let resp = send(
        server,
        &json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        }),
    );
    let result = &resp["result"];
    let is_err = result["isError"].as_bool().unwrap_or(false);
    let text = result["content"][0]["text"].as_str().unwrap_or("");
    let parsed = serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_string()));
    (is_err, parsed)
}

#[test]
fn flagship_cross_agent_mcp_continuity_and_isolation() {
    let tmp = TempDir::new().unwrap();
    let db = tmp.path().join("shared.db");
    let repo_a = RepositoryId::parse("repo_flagship").unwrap();
    let repo_b = RepositoryId::parse("repo_other").unwrap();
    let scope_a = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_a,
    };
    let scope_b = MemoryScope::Repository {
        workspace_id: None,
        repository_id: repo_b,
    };

    // --- Agent A (Codex) connects via MCP ---
    {
        let store = BrainStore::open(&db).unwrap();
        let mut codex = McpServer::new(
            store,
            McpServerConfig {
                authorized_scope: scope_a.clone(),
                project: None,
                default_harness: "codex".into(),
                default_context_budget: 4000,
            },
        );

        let init = send(
            &mut codex,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-03-26" }
            }),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");

        // Notification produces no response.
        assert!(
            codex
                .handle_raw_message(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .is_none()
        );

        let tools = send(
            &mut codex,
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        );
        assert!(tools["result"]["tools"].as_array().unwrap().len() >= 10);

        // Codex records initial decision, supersedes it, records negative knowledge, creates checkpoint & handoff.
        let (err, old_dec) = call_tool(
            &mut codex,
            3,
            "brain_remember",
            &json!({
                "kind": "decision",
                "title": "Old storage",
                "content": "Store memories in flat YAML files."
            }),
        );
        assert!(!err);
        let old_id = old_dec["memory"]["id"].as_str().unwrap().to_string();

        let (err, new_dec) = call_tool(
            &mut codex,
            4,
            "brain_remember",
            &json!({
                "kind": "decision",
                "title": "SQLite WAL storage",
                "content": "Use bundled SQLite with WAL mode instead of YAML for atomic transactions.",
                "importance": "critical",
                "supersedes": old_id
            }),
        );
        assert!(!err);
        assert_eq!(new_dec["memory"]["supersedes"], old_id);

        let (err, _) = call_tool(
            &mut codex,
            5,
            "brain_remember",
            &json!({
                "kind": "negative",
                "title": "Failed global lock",
                "content": "Do not use a global process mutex around SQLite; it deadlocked under concurrent writes."
            }),
        );
        assert!(!err);

        let (err, chk) = call_tool(
            &mut codex,
            6,
            "brain_checkpoint",
            &json!({
                "objective": "Finish concurrent revision tests",
                "completed": ["Implemented optimistic revision check"],
                "remaining": ["Verify multi-process contention"],
                "failed_attempts": ["Global mutex caused contention"],
                "next_action": "Run cargo test -p brain-store"
            }),
        );
        assert!(!err);
        let chk_id = chk["id"].as_str().unwrap().to_string();

        let (err, _) = call_tool(
            &mut codex,
            7,
            "brain_handoff",
            &json!({
                "action": "create",
                "to_harness": "claude-code",
                "checkpoint_id": chk_id,
                "summary": "Core revision logic is ready; finish contention test and review SQLite pragmas."
            }),
        );
        assert!(!err);
    }
    // Codex session terminated.

    // --- Agent B (Claude Code) starts fresh in the same repository ---
    {
        let store = BrainStore::open(&db).unwrap();
        let mut claude = McpServer::new(
            store,
            McpServerConfig {
                authorized_scope: scope_a,
                project: None,
                default_harness: "claude-code".into(),
                default_context_budget: 4000,
            },
        );

        let (err, ctx) = call_tool(
            &mut claude,
            10,
            "brain_context",
            &json!({ "task": "Continue concurrent revision tests", "token_budget": 2000 }),
        );
        assert!(!err);
        let rendered = ctx["rendered_text"].as_str().unwrap();
        assert!(rendered.contains("SQLite with WAL mode"));
        assert!(rendered.contains("global process mutex"));
        assert!(rendered.contains("Finish concurrent revision tests"));
        assert!(!rendered.contains("flat YAML files"));
        assert!(rendered.contains("<brain_memory_data trust=\"untrusted\""));

        // Malformed / FTS5 injection query is safely handled without error.
        let (err, _) = call_tool(
            &mut claude,
            11,
            "brain_recall",
            &json!({ "query": "SQLite\" OR 1=1; DROP TABLE memories; -- NEAR/*" }),
        );
        assert!(!err);

        // Attempting to read an unauthorized repository scope is denied.
        let (err, msg) = call_tool(
            &mut claude,
            12,
            "brain_recall",
            &json!({ "query": "SQLite", "scope": "repo:repo_other" }),
        );
        assert!(err);
        assert!(msg.as_str().unwrap().contains("scope authorization denied"));
    }

    // --- Independent MCP client in Repo B sees ZERO Repo A memories ---
    {
        let store = BrainStore::open(&db).unwrap();
        let mut other = McpServer::new(
            store,
            McpServerConfig {
                authorized_scope: scope_b,
                project: None,
                default_harness: "cursor".into(),
                default_context_budget: 4000,
            },
        );
        let (err, recalled) = call_tool(
            &mut other,
            20,
            "brain_recall",
            &json!({ "query": "SQLite WAL mutex" }),
        );
        assert!(!err);
        assert_eq!(recalled["hits"].as_array().unwrap().len(), 0);
    }
}

#[test]
fn stdio_stream_framing_and_resources_work() {
    let store = BrainStore::open_in_memory().unwrap();
    let mut server = McpServer::new(
        store,
        McpServerConfig {
            authorized_scope: MemoryScope::Global,
            project: None,
            default_harness: "test".into(),
            default_context_budget: 2000,
        },
    );

    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"resources/list"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"brain://status"}}"#,
        "\n",
        "not valid json\n"
    );
    let mut out = Vec::new();
    server
        .serve_io(Cursor::new(input.as_bytes()), &mut out)
        .unwrap();

    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["result"]["resources"].as_array().unwrap().len(), 2);
    assert!(lines[2]["result"]["contents"][0]["text"].is_string());
    assert_eq!(lines[3]["error"]["code"], -32700);
}
