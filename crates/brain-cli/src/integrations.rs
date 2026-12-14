use std::path::Path;

use brain_core::{BrainError, Result};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize)]
pub struct IntegrationInfo {
    pub harness: &'static str,
    pub mcp_status: &'static str,
    pub lifecycle_hooks_status: &'static str,
    pub config_format: &'static str,
    pub default_config_path: &'static str,
    pub notes: &'static str,
}

pub fn compatibility_matrix() -> Vec<IntegrationInfo> {
    vec![
        IntegrationInfo {
            harness: "codex",
            mcp_status: "config_implemented",
            lifecycle_hooks_status: "manual_instructions",
            config_format: "TOML ([mcp_servers.brain])",
            default_config_path: ".codex/config.toml or ~/.codex/config.toml",
            notes: "Stdio MCP server verified locally (`brain mcp --harness codex`); live Codex CLI testing pending.",
        },
        IntegrationInfo {
            harness: "claude-code",
            mcp_status: "config_implemented",
            lifecycle_hooks_status: "implemented_hooks",
            config_format: "JSON (.mcp.json + .claude/settings.json hooks)",
            default_config_path: ".mcp.json and .claude/settings.json",
            notes: "Stdio MCP server + SessionStart/Stop hook ingestion verified locally; live Claude Code testing pending.",
        },
        IntegrationInfo {
            harness: "cursor",
            mcp_status: "config_implemented",
            lifecycle_hooks_status: "planned",
            config_format: "JSON (.cursor/mcp.json)",
            default_config_path: ".cursor/mcp.json",
            notes: "Stdio MCP server verified locally (`brain mcp --harness cursor`); live Cursor testing pending.",
        },
        IntegrationInfo {
            harness: "opencode",
            mcp_status: "config_implemented",
            lifecycle_hooks_status: "planned",
            config_format: "JSON (opencode.json)",
            default_config_path: "opencode.json",
            notes: "Stdio local MCP entry under `mcp.brain` generated; live OpenCode testing pending.",
        },
        IntegrationInfo {
            harness: "grok-build",
            mcp_status: "config_implemented",
            lifecycle_hooks_status: "planned",
            config_format: "JSON (standard mcpServers)",
            default_config_path: ".grok/mcp.json",
            notes: "Generic stdio MCP config generated (`brain connect grok-build`); live Grok Build testing pending.",
        },
        IntegrationInfo {
            harness: "antigravity",
            mcp_status: "config_implemented",
            lifecycle_hooks_status: "planned",
            config_format: "JSON (standard mcpServers)",
            default_config_path: ".antigravity/mcp.json",
            notes: "Generic stdio MCP config generated (`brain connect antigravity`); live Antigravity testing pending.",
        },
        IntegrationInfo {
            harness: "t3code",
            mcp_status: "sidecar_config",
            lifecycle_hooks_status: "planned",
            config_format: "JSON sidecar manifest (see docs/integrations/t3code-adapter.md)",
            default_config_path: ".t3code/brain-sidecar.json",
            notes: "Sidecar MCP/CLI adapter config generated; no upstream fork required.",
        },
    ]
}

/// Generate a safe configuration snippet for a supported harness without mutating global user configs.
pub fn generate_config_snippet(
    harness: &str,
    brain_bin: &str,
    data_dir: Option<&Path>,
) -> Result<String> {
    let mut args = vec![
        "mcp".to_string(),
        "--harness".to_string(),
        harness.to_string(),
    ];
    if let Some(dir) = data_dir {
        args.push("--data-dir".to_string());
        args.push(dir.display().to_string());
    }

    match harness.to_ascii_lowercase().as_str() {
        "codex" => {
            let args_toml = args
                .iter()
                .map(|a| format!("\"{}\"", a.replace('\\', "\\\\").replace('"', "\\\"")))
                .collect::<Vec<_>>()
                .join(", ");
            Ok(format!(
                "# Add to .codex/config.toml or ~/.codex/config.toml\n\
                 [mcp_servers.brain]\n\
                 command = \"{bin}\"\n\
                 args = [{args_toml}]\n",
                bin = brain_bin.replace('\\', "\\\\").replace('"', "\\\"")
            ))
        }
        "claude" | "claude-code" => {
            let mcp = json!({
                "mcpServers": {
                    "brain": {
                        "command": brain_bin,
                        "args": args
                    }
                }
            });
            let hooks = json!({
                "hooks": {
                    "SessionStart": [{
                        "hooks": [{
                            "type": "command",
                            "command": format!("{brain_bin} context --budget 2000")
                        }]
                    }],
                    "Stop": [{
                        "hooks": [{
                            "type": "command",
                            "command": format!("{brain_bin} ingest --format claude-hook")
                        }]
                    }]
                }
            });
            let combined = json!({
                "mcp_json_file": ".mcp.json",
                "mcp_json": mcp,
                "claude_settings_file": ".claude/settings.json",
                "claude_settings": hooks
            });
            serde_json::to_string_pretty(&combined)
                .map_err(|e| BrainError::Serialization(e.to_string()))
        }
        "cursor" | "grok-build" | "antigravity" => {
            let cfg = json!({
                "mcpServers": {
                    "brain": {
                        "command": brain_bin,
                        "args": args
                    }
                }
            });
            serde_json::to_string_pretty(&cfg).map_err(|e| BrainError::Serialization(e.to_string()))
        }
        "t3code" => {
            let cfg = json!({
                "sidecar": "brain",
                "transport": "mcp-stdio",
                "command": brain_bin,
                "args": args,
                "hooks": {
                    "on_session_start": format!("{brain_bin} context --json --budget 1500"),
                    "on_session_end": format!("{brain_bin} ingest --format normalized")
                }
            });
            serde_json::to_string_pretty(&cfg).map_err(|e| BrainError::Serialization(e.to_string()))
        }
        "opencode" => {
            let mut cmd = vec![brain_bin.to_string()];
            cmd.extend(args);
            let cfg = json!({
                "mcp": {
                    "brain": {
                        "type": "local",
                        "command": cmd,
                        "enabled": true
                    }
                }
            });
            serde_json::to_string_pretty(&cfg).map_err(|e| BrainError::Serialization(e.to_string()))
        }
        other => Err(BrainError::Validation(format!(
            "unsupported harness '{other}'; supported: codex, claude-code, cursor, opencode, grok-build, antigravity, t3code"
        ))),
    }
}

/// Write a generated JSON/TOML config snippet safely to `target`:
/// - Never clobbers unrelated MCP servers or TOML sections when `target` already exists.
/// - Creates a `<target>.brain.bak` backup before modifying an existing file.
/// - Idempotent across repeated invocations.
pub fn write_config_file(target: &Path, content: &str) -> Result<()> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    if target.exists() {
        let existing = std::fs::read_to_string(target)?;
        // Backup existing file before mutating so changes are reversible.
        let mut bak = target.as_os_str().to_os_string();
        bak.push(".brain.bak");
        std::fs::write(std::path::PathBuf::from(bak), &existing)?;

        // Try JSON non-destructive merge first if both parse as JSON objects.
        if let (Ok(mut base), Ok(incoming)) = (
            serde_json::from_str::<Value>(&existing),
            serde_json::from_str::<Value>(content),
        ) {
            if merge_json_mcp_entry(&mut base, &incoming) {
                let merged = serde_json::to_string_pretty(&base)
                    .map_err(|e| BrainError::Serialization(e.to_string()))?;
                std::fs::write(target, format!("{merged}\n"))?;
                return Ok(());
            }
        }

        // Try TOML non-destructive merge for Codex (`[mcp_servers.brain]`).
        if let (Ok(mut base_tbl), Ok(inc_tbl)) = (
            existing.parse::<toml::Table>(),
            content.parse::<toml::Table>(),
        ) {
            if let Some(inc_servers) = inc_tbl.get("mcp_servers").and_then(toml::Value::as_table) {
                if let Some(brain_val) = inc_servers.get("brain") {
                    let servers = base_tbl
                        .entry("mcp_servers".to_string())
                        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
                    if let Some(tbl) = servers.as_table_mut() {
                        tbl.insert("brain".to_string(), brain_val.clone());
                        let rendered = toml::to_string_pretty(&base_tbl)
                            .map_err(|e| BrainError::Serialization(e.to_string()))?;
                        std::fs::write(target, rendered)?;
                        return Ok(());
                    }
                }
            }
        }
    }

    std::fs::write(target, content)?;
    Ok(())
}

fn merge_json_mcp_entry(base: &mut Value, incoming: &Value) -> bool {
    let Some(base_obj) = base.as_object_mut() else {
        return false;
    };
    let Some(inc_obj) = incoming.as_object() else {
        return false;
    };
    let mut merged = false;
    for section in ["mcpServers", "mcp"] {
        if let Some(inc_sec) = inc_obj.get(section).and_then(Value::as_object) {
            if let Some(brain_val) = inc_sec.get("brain") {
                let target_sec = base_obj
                    .entry(section.to_string())
                    .or_insert_with(|| Value::Object(serde_json::Map::new()));
                if let Some(t_obj) = target_sec.as_object_mut() {
                    t_obj.insert("brain".to_string(), brain_val.clone());
                    merged = true;
                }
            }
        }
    }
    merged
}

/// Remove the `brain` MCP entry from a JSON or TOML config file (`.mcp.json`,
/// `.cursor/mcp.json`, `.antigravity/mcp.json`, `opencode.json`, `.codex/config.toml`)
/// while preserving all other servers and writing a `.brain.bak` backup.
pub fn disconnect_json_config(target: &Path) -> Result<bool> {
    if !target.exists() {
        return Ok(false);
    }
    let raw = std::fs::read_to_string(target)?;

    // JSON path
    if let Ok(mut val) = serde_json::from_str::<Value>(&raw) {
        let mut removed = false;
        if let Some(obj) = val.get_mut("mcpServers").and_then(Value::as_object_mut) {
            removed |= obj.remove("brain").is_some();
        }
        if let Some(obj) = val.get_mut("mcp").and_then(Value::as_object_mut) {
            removed |= obj.remove("brain").is_some();
        }
        if removed {
            let mut bak = target.as_os_str().to_os_string();
            bak.push(".brain.bak");
            std::fs::write(std::path::PathBuf::from(bak), &raw)?;
            let updated = serde_json::to_string_pretty(&val)
                .map_err(|e| BrainError::Serialization(e.to_string()))?;
            std::fs::write(target, format!("{updated}\n"))?;
        }
        return Ok(removed);
    }

    // TOML path (Codex `[mcp_servers.brain]`)
    if let Ok(mut tbl) = raw.parse::<toml::Table>() {
        let removed = tbl
            .get_mut("mcp_servers")
            .and_then(toml::Value::as_table_mut)
            .is_some_and(|s| s.remove("brain").is_some());
        if removed {
            let mut bak = target.as_os_str().to_os_string();
            bak.push(".brain.bak");
            std::fs::write(std::path::PathBuf::from(bak), &raw)?;
            let rendered = toml::to_string_pretty(&tbl)
                .map_err(|e| BrainError::Serialization(e.to_string()))?;
            std::fs::write(target, rendered)?;
        }
        return Ok(removed);
    }

    Err(BrainError::Config(format!(
        "failed to parse {} as JSON or TOML",
        target.display()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn connect_and_disconnect_preserve_existing_json_and_toml_servers() {
        let tmp = TempDir::new().unwrap();

        // 1. JSON merge preserves existing MCP server (e.g. Antigravity / Cursor)
        let ag_path = tmp.path().join("antigravity_mcp.json");
        std::fs::write(
            &ag_path,
            r#"{"mcpServers":{"other_tool":{"command":"other","args":[]}}}"#,
        )
        .unwrap();
        let snippet = generate_config_snippet("antigravity", "/usr/local/bin/brain", None).unwrap();
        write_config_file(&ag_path, &snippet).unwrap();
        assert!(tmp.path().join("antigravity_mcp.json.brain.bak").exists());
        let merged: Value =
            serde_json::from_str(&std::fs::read_to_string(&ag_path).unwrap()).unwrap();
        assert!(merged["mcpServers"]["other_tool"].is_object());
        assert_eq!(
            merged["mcpServers"]["brain"]["command"],
            "/usr/local/bin/brain"
        );

        assert!(disconnect_json_config(&ag_path).unwrap());
        let after: Value =
            serde_json::from_str(&std::fs::read_to_string(&ag_path).unwrap()).unwrap();
        assert!(after["mcpServers"]["other_tool"].is_object());
        assert!(after["mcpServers"].get("brain").is_none());

        // 2. TOML merge preserves existing Codex settings & other MCP servers
        let codex_path = tmp.path().join("config.toml");
        std::fs::write(
            &codex_path,
            "model = \"gpt-5\"\n\n[mcp_servers.docs]\ncommand = \"docs-mcp\"\n",
        )
        .unwrap();
        let codex_snip = generate_config_snippet("codex", "/usr/local/bin/brain", None).unwrap();
        write_config_file(&codex_path, &codex_snip).unwrap();
        let merged_toml: toml::Table = std::fs::read_to_string(&codex_path)
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(merged_toml["model"].as_str(), Some("gpt-5"));
        assert!(merged_toml["mcp_servers"]["docs"].is_table());
        assert_eq!(
            merged_toml["mcp_servers"]["brain"]["command"].as_str(),
            Some("/usr/local/bin/brain")
        );

        assert!(disconnect_json_config(&codex_path).unwrap());
        let after_toml: toml::Table = std::fs::read_to_string(&codex_path)
            .unwrap()
            .parse()
            .unwrap();
        assert!(after_toml["mcp_servers"]["docs"].is_table());
        assert!(
            after_toml["mcp_servers"]
                .as_table()
                .unwrap()
                .get("brain")
                .is_none()
        );
    }
}
