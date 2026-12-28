use std::path::Path;

use brain_core::{BrainError, Result};
use brain_store::shell_quote;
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
                            "command": format!("{} context --budget 2000", shell_quote(brain_bin))
                        }]
                    }],
                    "Stop": [{
                        "hooks": [{
                            "type": "command",
                            "command": format!("{} ingest --format claude-hook", shell_quote(brain_bin))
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

pub fn is_claude(harness: &str) -> bool {
    matches!(
        harness.to_ascii_lowercase().as_str(),
        "claude" | "claude-code"
    )
}

/// Whether `target` is a Claude Code settings file (hooks) rather than an MCP config.
pub fn is_claude_settings(target: &Path) -> bool {
    target
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| matches!(n, "settings.json" | "settings.local.json"))
}

/// Pick the part of the combined Claude Code snippet that belongs in `target`.
pub fn claude_file_content(snippet: &str, target: &Path) -> Result<String> {
    let combined: Value =
        serde_json::from_str(snippet).map_err(|e| BrainError::Serialization(e.to_string()))?;
    let part = if is_claude_settings(target) {
        "claude_settings"
    } else {
        "mcp_json"
    };
    pretty(&combined[part])
}

fn pretty(value: &Value) -> Result<String> {
    serde_json::to_string_pretty(value)
        .map(|s| format!("{s}\n"))
        .map_err(|e| BrainError::Serialization(e.to_string()))
}

/// Write a generated JSON/TOML config snippet safely to `target`:
/// - Merges into an existing file, or fails without touching it when that is not possible.
/// - Creates a `<target>.brain.bak` backup before modifying an existing file.
/// - Idempotent across repeated invocations.
pub fn write_config_file(target: &Path, content: &str) -> Result<()> {
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let existing = if target.exists() {
        std::fs::read_to_string(target)?
    } else {
        String::new()
    };
    if existing.trim().is_empty() {
        std::fs::write(target, content)?;
        return Ok(());
    }

    let merged = merge_config(&existing, content).ok_or_else(|| {
        BrainError::Config(format!(
            "cannot safely merge into {} (comments or an unexpected layout?); nothing was changed. Run the same command without --output and add the snippet yourself",
            target.display()
        ))
    })??;
    if merged != existing {
        write_backup(target, &existing)?;
        std::fs::write(target, merged)?;
    }
    Ok(())
}

fn write_backup(target: &Path, content: &str) -> Result<()> {
    let mut bak = target.as_os_str().to_os_string();
    bak.push(".brain.bak");
    std::fs::write(std::path::PathBuf::from(bak), content)?;
    Ok(())
}

/// Merge `content` into `existing`, or return `None` if the two cannot be combined.
fn merge_config(existing: &str, content: &str) -> Option<Result<String>> {
    if let Ok(incoming) = serde_json::from_str::<Value>(content) {
        let mut base = serde_json::from_str::<Value>(existing).ok()?;
        let merged = if incoming.get("sidecar").is_some() {
            // A sidecar manifest is entirely ours, so only replace a previous one.
            let ours = base.get("sidecar") == incoming.get("sidecar");
            base = incoming;
            ours
        } else if let Some(hooks) = incoming.get("hooks") {
            merge_claude_hooks(&mut base, hooks)
        } else {
            merge_json_mcp_entry(&mut base, &incoming)
        };
        return merged.then(|| pretty(&base));
    }

    // TOML merge for Codex (`[mcp_servers.brain]`).
    let mut base = existing.parse::<toml::Table>().ok()?;
    let incoming = content.parse::<toml::Table>().ok()?;
    let brain = incoming.get("mcp_servers")?.get("brain")?.clone();
    let servers = base
        .entry("mcp_servers".to_string())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()?;
    if servers.get("brain") == Some(&brain) {
        return Some(Ok(existing.to_string()));
    }
    servers.insert("brain".to_string(), brain);
    // Appending keeps the user's comments and formatting; re-render only if that is not enough.
    let appended = format!("{}\n\n{content}", existing.trim_end());
    if appended.parse::<toml::Table>().ok().as_ref() == Some(&base) {
        return Some(Ok(appended));
    }
    Some(toml::to_string_pretty(&base).map_err(|e| BrainError::Serialization(e.to_string())))
}

const CLAUDE_HOOK_SUFFIXES: [&str; 2] = [" context --budget 2000", " ingest --format claude-hook"];

/// Drop brain's own hook commands, keeping every other hook. Returns whether any were removed.
fn remove_claude_hooks(base: &mut Value) -> bool {
    let Some(events) = base.get_mut("hooks").and_then(Value::as_object_mut) else {
        return false;
    };
    let mut removed = false;
    for groups in events.values_mut().filter_map(Value::as_array_mut) {
        groups.retain_mut(|group| {
            let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let before = hooks.len();
            hooks.retain(|hook| {
                !hook
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| CLAUDE_HOOK_SUFFIXES.iter().any(|s| c.ends_with(s)))
            });
            let changed = hooks.len() != before;
            removed |= changed;
            !(changed && hooks.is_empty())
        });
    }
    if removed {
        events.retain(|_, groups| groups.as_array().is_none_or(|g| !g.is_empty()));
        if events.is_empty()
            && let Some(obj) = base.as_object_mut()
        {
            obj.remove("hooks");
        }
    }
    removed
}

fn merge_claude_hooks(base: &mut Value, incoming: &Value) -> bool {
    remove_claude_hooks(base);
    let (Some(base), Some(incoming)) = (base.as_object_mut(), incoming.as_object()) else {
        return false;
    };
    let Some(events) = base
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
    else {
        return false;
    };
    for (event, groups) in incoming {
        let Some(target) = events
            .entry(event.clone())
            .or_insert_with(|| json!([]))
            .as_array_mut()
        else {
            return false;
        };
        target.extend(groups.as_array().into_iter().flatten().cloned());
    }
    true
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
        if let Some(inc_sec) = inc_obj.get(section).and_then(Value::as_object)
            && let Some(brain_val) = inc_sec.get("brain")
        {
            let target_sec = base_obj
                .entry(section.to_string())
                .or_insert_with(|| Value::Object(serde_json::Map::new()));
            if let Some(t_obj) = target_sec.as_object_mut() {
                t_obj.insert("brain".to_string(), brain_val.clone());
                merged = true;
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
        removed |= remove_claude_hooks(&mut val);
        if removed {
            write_backup(target, &raw)?;
            std::fs::write(target, pretty(&val)?)?;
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
            write_backup(target, &raw)?;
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
