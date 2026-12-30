use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpClientKind {
    Antigravity,
    ClaudeCode,
    Cursor,
    Codex,
    Windsurf,
}

impl McpClientKind {
    pub const ALL: &'static [McpClientKind] = &[
        McpClientKind::Antigravity,
        McpClientKind::ClaudeCode,
        McpClientKind::Cursor,
        McpClientKind::Codex,
        McpClientKind::Windsurf,
    ];

    pub fn id(self) -> &'static str {
        match self {
            McpClientKind::Antigravity => "antigravity",
            McpClientKind::ClaudeCode => "claude-code",
            McpClientKind::Cursor => "cursor",
            McpClientKind::Codex => "codex",
            McpClientKind::Windsurf => "windsurf",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            McpClientKind::Antigravity => "Antigravity",
            McpClientKind::ClaudeCode => "Claude Code",
            McpClientKind::Cursor => "Cursor",
            McpClientKind::Codex => "Codex",
            McpClientKind::Windsurf => "Windsurf",
        }
    }

    pub fn config_path(self) -> Option<PathBuf> {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)?;
        Some(match self {
            McpClientKind::Antigravity => home.join(".gemini").join("config").join("mcp_config.json"),
            McpClientKind::ClaudeCode => home.join(".claude.json"),
            McpClientKind::Cursor => home.join(".cursor").join("mcp.json"),
            McpClientKind::Codex => home.join(".codex").join("config.toml"),
            McpClientKind::Windsurf => home
                .join(".codeium")
                .join("windsurf")
                .join("mcp_config.json"),
        })
    }
}

#[derive(Debug, Clone)]
pub struct McpClientStatus {
    pub client: McpClientKind,
    pub name: &'static str,
    pub config_path: PathBuf,
    pub detected: bool,
    pub installed: bool,
    pub installed_url: Option<String>,
}

pub fn list_mcp_client_statuses() -> Vec<McpClientStatus> {
    McpClientKind::ALL
        .iter()
        .filter_map(|&client| {
            let path = client.config_path()?;
            Some(inspect_client_at(client, &path))
        })
        .collect()
}

pub fn inspect_client_at(client: McpClientKind, path: &Path) -> McpClientStatus {
    let detected = path.exists() || path.parent().is_some_and(|p| p.exists());
    let installed_url = match client {
        McpClientKind::Codex => read_codex_tapline_url(path),
        _ => read_json_tapline_url(path),
    };
    McpClientStatus {
        client,
        name: client.display_name(),
        config_path: path.to_path_buf(),
        detected,
        installed: installed_url.is_some(),
        installed_url,
    }
}

pub fn install_mcp_to_client(client: McpClientKind, url: &str) -> Result<PathBuf> {
    let path = client
        .config_path()
        .ok_or_else(|| anyhow!("无法获取当前用户主目录"))?;
    install_mcp_to_path(client, &path, url)?;
    Ok(path)
}

pub fn uninstall_mcp_from_client(client: McpClientKind) -> Result<PathBuf> {
    let path = client
        .config_path()
        .ok_or_else(|| anyhow!("无法获取当前用户主目录"))?;
    uninstall_mcp_from_path(client, &path)?;
    Ok(path)
}

pub fn install_mcp_to_path(client: McpClientKind, path: &Path, url: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory {}", parent.display()))?;
    }
    match client {
        McpClientKind::Codex => upsert_codex_toml(path, url),
        McpClientKind::Antigravity => upsert_json_server(
            path,
            json!({
                "disabled": false,
                "serverUrl": url,
            }),
        ),
        McpClientKind::Windsurf => upsert_json_server(
            path,
            json!({
                "serverUrl": url,
            }),
        ),
        McpClientKind::ClaudeCode | McpClientKind::Cursor => upsert_json_server(
            path,
            json!({
                "type": "http",
                "url": url,
            }),
        ),
    }
}

pub fn uninstall_mcp_from_path(client: McpClientKind, path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    match client {
        McpClientKind::Codex => remove_codex_toml(path),
        _ => remove_json_server(path),
    }
}

pub fn snippet_json_for_url(url: &str) -> String {
    serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "tapline": {
                "type": "http",
                "url": url,
                "serverUrl": url
            }
        }
    }))
    .unwrap_or_default()
}

fn read_json_tapline_url(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let entry = val.get("mcpServers")?.get("tapline")?;
    entry
        .get("serverUrl")
        .or_else(|| entry.get("url"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

fn upsert_json_server(path: &Path, entry: Value) -> Result<()> {
    let mut root = if path.exists() {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        if raw.trim().is_empty() {
            Value::Object(Map::new())
        } else {
            serde_json::from_str::<Value>(&raw)
                .with_context(|| format!("invalid JSON in {}", path.display()))?
        }
    } else {
        Value::Object(Map::new())
    };

    let obj = root
        .as_object_mut()
        .ok_or_else(|| anyhow!("root JSON in {} is not an object", path.display()))?;
    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !servers.is_object() {
        *servers = Value::Object(Map::new());
    }
    if let Some(map) = servers.as_object_mut() {
        map.insert("tapline".to_string(), entry);
    }

    let formatted = serde_json::to_string_pretty(&root)?;
    fs::write(path, format!("{formatted}\n"))
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
}

fn remove_json_server(path: &Path) -> Result<()> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(());
    }
    let mut root: Value = serde_json::from_str(&raw)
        .with_context(|| format!("invalid JSON in {}", path.display()))?;
    if let Some(servers) = root.get_mut("mcpServers").and_then(|v| v.as_object_mut()) {
        servers.remove("tapline");
    }
    let formatted = serde_json::to_string_pretty(&root)?;
    fs::write(path, format!("{formatted}\n"))
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
}

fn read_codex_tapline_url(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let mut in_section = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_section = t == "[mcp_servers.tapline]";
            continue;
        }
        if in_section {
            if let Some(rest) = t.strip_prefix("url") {
                let rest = rest.trim_start();
                if let Some(rhs) = rest.strip_prefix('=') {
                    let v = rhs.trim().trim_matches('"').trim_matches('\'');
                    if !v.is_empty() {
                        return Some(v.to_string());
                    }
                }
            }
        }
    }
    None
}

fn strip_codex_tapline_section(raw: &str) -> String {
    let mut out = Vec::new();
    let mut skipping = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            if t == "[mcp_servers.tapline]" || t.starts_with("[mcp_servers.tapline.") {
                skipping = true;
                continue;
            } else {
                skipping = false;
            }
        }
        if !skipping {
            out.push(line);
        }
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}

fn upsert_codex_toml(path: &Path, url: &str) -> Result<()> {
    let existing = if path.exists() {
        fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?
    } else {
        String::new()
    };
    let cleaned = strip_codex_tapline_section(&existing);
    let block = format!("[mcp_servers.tapline]\nurl = \"{url}\"\n");
    let final_text = if cleaned.trim().is_empty() {
        block
    } else {
        format!("{cleaned}\n\n{block}")
    };
    fs::write(path, final_text)
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
}

fn remove_codex_toml(path: &Path) -> Result<()> {
    let existing = fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let cleaned = strip_codex_tapline_section(&existing);
    let final_text = if cleaned.is_empty() {
        String::new()
    } else {
        format!("{cleaned}\n")
    };
    fs::write(path, final_text)
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_install_and_uninstall_preserves_other_servers() {
        let dir = std::env::temp_dir().join(format!("tapline-mcp-inst-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("mcp_config.json");
        fs::write(
            &cfg,
            r#"{"mcpServers":{"existing":{"serverUrl":"http://localhost:8000/mcp"}},"otherKey":42}"#,
        )
        .unwrap();

        install_mcp_to_path(McpClientKind::Antigravity, &cfg, "http://127.0.0.1:19090/mcp")
            .unwrap();
        let st = inspect_client_at(McpClientKind::Antigravity, &cfg);
        assert!(st.installed);
        assert_eq!(st.installed_url.as_deref(), Some("http://127.0.0.1:19090/mcp"));

        let parsed: Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(parsed["otherKey"], json!(42));
        assert!(parsed["mcpServers"]["existing"].is_object());
        assert_eq!(
            parsed["mcpServers"]["tapline"]["serverUrl"],
            json!("http://127.0.0.1:19090/mcp")
        );

        uninstall_mcp_from_path(McpClientKind::Antigravity, &cfg).unwrap();
        let st2 = inspect_client_at(McpClientKind::Antigravity, &cfg);
        assert!(!st2.installed);
        let parsed2: Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
        assert!(parsed2["mcpServers"]["existing"].is_object());
        assert!(parsed2["mcpServers"].get("tapline").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_toml_upsert_and_remove_preserves_comments_and_sections() {
        let dir = std::env::temp_dir().join(format!("tapline-codex-inst-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.toml");
        fs::write(
            &cfg,
            "# User comment\nmodel = \"gpt-5\"\n\n[mcp_servers.other]\nurl = \"http://localhost:9000\"\n",
        )
        .unwrap();

        install_mcp_to_path(McpClientKind::Codex, &cfg, "http://127.0.0.1:19090/mcp").unwrap();
        let st = inspect_client_at(McpClientKind::Codex, &cfg);
        assert!(st.installed);
        assert_eq!(st.installed_url.as_deref(), Some("http://127.0.0.1:19090/mcp"));

        // Update port cleanly without duplicating section
        install_mcp_to_path(McpClientKind::Codex, &cfg, "http://127.0.0.1:19099/mcp").unwrap();
        let raw = fs::read_to_string(&cfg).unwrap();
        assert_eq!(raw.matches("[mcp_servers.tapline]").count(), 1);
        assert!(raw.contains("# User comment"));
        assert!(raw.contains("[mcp_servers.other]"));

        uninstall_mcp_from_path(McpClientKind::Codex, &cfg).unwrap();
        let raw2 = fs::read_to_string(&cfg).unwrap();
        assert!(!raw2.contains("[mcp_servers.tapline]"));
        assert!(raw2.contains("[mcp_servers.other]"));

        let _ = fs::remove_dir_all(&dir);
    }
}
