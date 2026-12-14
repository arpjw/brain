use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::Value;
use tempfile::TempDir;

fn brain_bin() -> &'static str {
    env!("CARGO_BIN_EXE_brain")
}

#[test]
fn cli_full_vertical_slice_and_mcp_subprocess() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let work_dir = tmp.path().join("project");
    std::fs::create_dir(&work_dir).unwrap();

    let run = |args: &[&str]| -> String {
        let out = Command::new(brain_bin())
            .arg("--data-dir")
            .arg(&data_dir)
            .arg("--cwd")
            .arg(&work_dir)
            .args(args)
            .output()
            .expect("failed to run brain");
        assert!(
            out.status.success(),
            "brain {args:?} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };

    // 1. Init
    let init_json: Value = serde_json::from_str(&run(&["init", "--json"])).unwrap();
    assert_eq!(init_json["initialized"], true);

    // 2. Remember with synthetic secret -> redacted before persistence
    let rem_json: Value = serde_json::from_str(&run(&[
        "remember",
        "--kind",
        "decision",
        "--title",
        "Storage choice",
        "--json",
        "Use SQLite WAL; never persist sk-proj-SYNTHETIC0123456789abcdefghij.",
    ]))
    .unwrap();
    let mem_id = rem_json["memory"]["id"].as_str().unwrap().to_string();
    assert_eq!(rem_json["redactions_applied"], 1);
    assert!(
        !rem_json["memory"]["content"]
            .as_str()
            .unwrap()
            .contains("SYNTHETIC")
    );

    // 3. Recall in a brand-new process
    let recall_json: Value =
        serde_json::from_str(&run(&["recall", "Why SQLite WAL?", "--json"])).unwrap();
    assert_eq!(recall_json["hits"].as_array().unwrap().len(), 1);
    assert_eq!(recall_json["hits"][0]["memory"]["id"], mem_id);

    // 4. Checkpoint + Context
    let _ = run(&[
        "checkpoint",
        "--objective",
        "Verify CLI vertical slice",
        "--completed",
        "Init and remember",
        "--remaining",
        "Verify MCP subprocess",
        "--json",
    ]);
    let ctx_text = run(&["context", "--budget", "2000"]);
    assert!(ctx_text.contains("Verify CLI vertical slice"));
    assert!(ctx_text.contains("<brain_memory_data trust=\"untrusted\""));

    // 5. Connect generates safe Codex & Claude Code configs to isolated files
    let codex_cfg = tmp.path().join("codex.toml");
    let _ = run(&["connect", "codex", "--output", codex_cfg.to_str().unwrap()]);
    assert!(
        std::fs::read_to_string(&codex_cfg)
            .unwrap()
            .contains("[mcp_servers.brain]")
    );

    let cursor_cfg = tmp.path().join("cursor.json");
    let _ = run(&[
        "connect",
        "cursor",
        "--output",
        cursor_cfg.to_str().unwrap(),
    ]);
    assert!(
        std::fs::read_to_string(&cursor_cfg)
            .unwrap()
            .contains("mcpServers")
    );
    let _ = run(&[
        "disconnect",
        "cursor",
        "--target",
        cursor_cfg.to_str().unwrap(),
    ]);
    assert!(
        !std::fs::read_to_string(&cursor_cfg)
            .unwrap()
            .contains("\"brain\"")
    );

    // 6. Doctor passes
    let doc_json: Value = serde_json::from_str(&run(&["doctor", "--json"])).unwrap();
    assert_eq!(doc_json["ok"], true);

    // 7. Real `brain mcp` subprocess over stdio
    let mut child = Command::new(brain_bin())
        .arg("--data-dir")
        .arg(&data_dir)
        .arg("--cwd")
        .arg(&work_dir)
        .args(["mcp", "--harness", "claude-code"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-03-26"}}}}"#
        )
        .unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"brain_recall","arguments":{{"query":"SQLite WAL"}}}}}}"#
        )
        .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "brain");
    assert_eq!(lines[1]["result"]["isError"], false);
    assert!(
        lines[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains(&mem_id)
    );
}
