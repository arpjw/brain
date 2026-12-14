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

/// Write a generated JSON/TOML config snippet to an isolated target file (never touching global defaults implicitly).
pub fn write_config_file(target: &Path, content: &str) -> Result<()> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(target, content)?;
    Ok(())
}

/// Remove the `brain` MCP entry from a JSON config file (`.mcp.json`, `.cursor/mcp.json`, `opencode.json`).
pub fn disconnect_json_config(target: &Path) -> Result<bool> {
    if !target.exists() {
        return Ok(false);
    }
    let raw = std::fs::read_to_string(target)?;
    let mut val: Value = serde_json::from_str(&raw)
        .map_err(|e| BrainError::Config(format!("failed to parse {}: {e}", target.display())))?;
    let mut removed = false;
    if let Some(obj) = val.get_mut("mcpServers").and_then(Value::as_object_mut) {
        removed |= obj.remove("brain").is_some();
    }
    if let Some(obj) = val.get_mut("mcp").and_then(Value::as_object_mut) {
        removed |= obj.remove("brain").is_some();
    }
    if removed {
        let updated = serde_json::to_string_pretty(&val)
            .map_err(|e| BrainError::Serialization(e.to_string()))?;
        std::fs::write(target, format!("{updated}\n"))?;
    }
    Ok(removed)
}
