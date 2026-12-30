use std::path::PathBuf;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::codec::json_path_set;
use crate::model::{HeaderEntry, RowColor};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SslBypassRule {
    pub id: String,
    pub enabled: bool,
    pub host_pattern: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub url_pattern: String,
    #[serde(default)]
    pub exclude_pattern: String,
    /// Supports include (`GET`, `POST,PUT`) or exclude (`!OPTIONS`, `!OPTIONS,HEAD`).
    #[serde(default)]
    pub method: Option<String>,
    /// HTTP status to return (e.g. 403, 404, 500, 204).
    #[serde(default = "default_block_status")]
    pub status_code: u16,
    #[serde(default)]
    pub body: String,
}

fn default_block_status() -> u16 {
    403
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapLocalRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub url_pattern: String,
    #[serde(default)]
    pub exclude_pattern: String,
    /// Supports include (`GET`, `POST,PUT`) or exclude (`!OPTIONS`, `!OPTIONS,HEAD`).
    #[serde(default)]
    pub method: Option<String>,
    pub local_path: PathBuf,
    pub status_code: u16,
    pub content_type: Option<String>,
    pub extra_headers: Vec<HeaderEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapRemoteRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub url_pattern: String,
    #[serde(default)]
    pub exclude_pattern: String,
    /// Supports include (`GET`, `POST,PUT`) or exclude (`!OPTIONS`, `!OPTIONS,HEAD`).
    #[serde(default)]
    pub method: Option<String>,
    pub target_scheme: String,
    pub target_host: String,
    pub target_port: u16,
    pub target_path_prefix: Option<String>,
    pub preserve_host_header: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RewriteTarget {
    Request,
    Response,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RewriteAction {
    SetHeader { name: String, value: String },
    RemoveHeader { name: String },
    SetQueryParam { name: String, value: String },
    SetStatus { status: u16 },
    ReplaceBodyRegex { pattern: String, replacement: String },
    SetJsonPath { path: String, json_value: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewriteRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub url_pattern: String,
    #[serde(default)]
    pub exclude_pattern: String,
    /// Supports include (`GET`, `POST,PUT`) or exclude (`!OPTIONS`, `!OPTIONS,HEAD`).
    #[serde(default)]
    pub method: Option<String>,
    pub target: RewriteTarget,
    pub action: RewriteAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BreakpointPhase {
    Request,
    Response,
    Both,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BreakpointRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub url_pattern: String,
    #[serde(default)]
    pub exclude_pattern: String,
    /// Supports include (`GET`, `POST,PUT`) or exclude (`!OPTIONS`, `!OPTIONS,HEAD`).
    #[serde(default)]
    pub method: Option<String>,
    pub phase: BreakpointPhase,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThrottleRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub host_pattern: String,
    pub latency_ms: u64,
    pub downstream_kbps: u64,
    pub upstream_kbps: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HighlightRule {
    pub id: String,
    pub enabled: bool,
    pub url_pattern: String,
    pub min_status: Option<u16>,
    pub color: RowColor,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleGroup {
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleSet {
    pub master_enabled: bool,
    pub ssl_bypass: Vec<SslBypassRule>,
    pub blocks: Vec<BlockRule>,
    pub map_local: Vec<MapLocalRule>,
    pub map_remote: Vec<MapRemoteRule>,
    pub rewrites: Vec<RewriteRule>,
    pub breakpoints: Vec<BreakpointRule>,
    pub throttles: Vec<ThrottleRule>,
    pub highlights: Vec<HighlightRule>,
    pub host_overrides: Vec<(String, String)>,
}

impl Default for RuleSet {
    fn default() -> Self {
        Self {
            master_enabled: true,
            ssl_bypass: vec![
                SslBypassRule {
                    id: "default-ms-update".into(),
                    enabled: true,
                    host_pattern: "*.windowsupdate.com".into(),
                    note: "Windows Update 证书固定".into(),
                },
                SslBypassRule {
                    id: "default-apple-push".into(),
                    enabled: true,
                    host_pattern: "*.apple.com".into(),
                    note: "Apple 证书固定".into(),
                },
            ],
            blocks: Vec::new(),
            map_local: Vec::new(),
            map_remote: Vec::new(),
            rewrites: Vec::new(),
            breakpoints: Vec::new(),
            throttles: Vec::new(),
            highlights: Vec::new(),
            host_overrides: Vec::new(),
        }
    }
}

/// Evaluates HTTP method filters with both include and exclude syntax:
/// - `None` / `""` / `"*"` -> match all methods
/// - `"GET"` / `"POST,PUT"` -> match only listed methods
/// - `"!OPTIONS"` / `"!OPTIONS,HEAD"` -> match every method EXCEPT listed ones
pub fn method_matches(filter: Option<&str>, method: &str) -> bool {
    let Some(raw) = filter else {
        return true;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "*" {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix('!').or_else(|| trimmed.strip_prefix('-')) {
        let excluded: Vec<&str> = rest
            .split(',')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if excluded.is_empty() {
            return true;
        }
        return !excluded.iter().any(|m| m.eq_ignore_ascii_case(method));
    }
    let included: Vec<&str> = trimmed
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if included.is_empty() {
        return true;
    }
    included.iter().any(|m| m.eq_ignore_ascii_case(method))
}

/// Matches comma-separated include patterns and rejects if any comma-separated exclude pattern hits.
pub fn url_matches_with_exclude(pattern: &str, exclude: &str, url: &str) -> bool {
    let inc_hit = pattern
        .split(',')
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .any(|p| wildcard_match(p, url));
    if !inc_hit {
        return false;
    }
    if !exclude.trim().is_empty() {
        let exc_hit = exclude
            .split(',')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .any(|p| wildcard_match(p, url));
        if exc_hit {
            return false;
        }
    }
    true
}

impl RuleSet {
    pub fn active_rule_count(&self) -> usize {
        if !self.master_enabled {
            return 0;
        }
        self.blocks.iter().filter(|r| r.enabled).count()
            + self.map_local.iter().filter(|r| r.enabled).count()
            + self.map_remote.iter().filter(|r| r.enabled).count()
            + self.rewrites.iter().filter(|r| r.enabled).count()
            + self.breakpoints.iter().filter(|r| r.enabled).count()
            + self.throttles.iter().filter(|r| r.enabled).count()
    }

    pub fn should_bypass_ssl(&self, host: &str) -> bool {
        self.ssl_bypass
            .iter()
            .any(|r| r.enabled && wildcard_match(&r.host_pattern, host))
    }

    pub fn add_ssl_bypass(&mut self, host: &str, note: &str) {
        if self
            .ssl_bypass
            .iter()
            .any(|r| r.host_pattern.eq_ignore_ascii_case(host))
        {
            for r in &mut self.ssl_bypass {
                if r.host_pattern.eq_ignore_ascii_case(host) {
                    r.enabled = true;
                }
            }
            return;
        }
        self.ssl_bypass.push(SslBypassRule {
            id: uuid::Uuid::new_v4().to_string(),
            enabled: true,
            host_pattern: host.to_string(),
            note: note.to_string(),
        });
    }

    pub fn match_block(&self, method: &str, url: &str) -> Option<&BlockRule> {
        if !self.master_enabled {
            return None;
        }
        self.blocks.iter().find(|r| {
            r.enabled
                && method_matches(r.method.as_deref(), method)
                && url_matches_with_exclude(&r.url_pattern, &r.exclude_pattern, url)
        })
    }

    pub fn match_map_local(&self, method: &str, url: &str) -> Option<&MapLocalRule> {
        if !self.master_enabled {
            return None;
        }
        self.map_local.iter().find(|r| {
            r.enabled
                && method_matches(r.method.as_deref(), method)
                && url_matches_with_exclude(&r.url_pattern, &r.exclude_pattern, url)
        })
    }

    pub fn match_map_remote(&self, method: &str, url: &str) -> Option<&MapRemoteRule> {
        if !self.master_enabled {
            return None;
        }
        self.map_remote.iter().find(|r| {
            r.enabled
                && method_matches(r.method.as_deref(), method)
                && url_matches_with_exclude(&r.url_pattern, &r.exclude_pattern, url)
        })
    }

    pub fn match_breakpoint(
        &self,
        method: &str,
        url: &str,
        phase: BreakpointPhase,
    ) -> Option<&BreakpointRule> {
        if !self.master_enabled {
            return None;
        }
        self.breakpoints.iter().find(|r| {
            r.enabled
                && (r.phase == BreakpointPhase::Both || r.phase == phase)
                && method_matches(r.method.as_deref(), method)
                && url_matches_with_exclude(&r.url_pattern, &r.exclude_pattern, url)
        })
    }

    pub fn matching_rewrites(
        &self,
        method: &str,
        url: &str,
        target: RewriteTarget,
    ) -> Vec<&RewriteRule> {
        if !self.master_enabled {
            return Vec::new();
        }
        self.rewrites
            .iter()
            .filter(|r| {
                r.enabled
                    && r.target == target
                    && method_matches(r.method.as_deref(), method)
                    && url_matches_with_exclude(&r.url_pattern, &r.exclude_pattern, url)
            })
            .collect()
    }

    pub fn match_throttle(&self, host: &str) -> Option<&ThrottleRule> {
        if !self.master_enabled {
            return None;
        }
        self.throttles
            .iter()
            .find(|r| r.enabled && wildcard_match(&r.host_pattern, host))
    }

    pub fn match_highlight(&self, url: &str, status: Option<u16>) -> RowColor {
        for r in &self.highlights {
            if !r.enabled {
                continue;
            }
            if !r.url_pattern.is_empty() && !wildcard_match(&r.url_pattern, url) {
                continue;
            }
            if let Some(min_s) = r.min_status
                && status.is_none_or(|s| s < min_s)
            {
                continue;
            }
            return r.color;
        }
        RowColor::None
    }
}

pub fn apply_rewrite_to_headers(headers: &mut Vec<HeaderEntry>, action: &RewriteAction) -> bool {
    match action {
        RewriteAction::SetHeader { name, value } => {
            if let Some(existing) = headers
                .iter_mut()
                .find(|h| h.name.eq_ignore_ascii_case(name))
            {
                existing.value = value.clone();
            } else {
                headers.push(HeaderEntry::new(name, value));
            }
            true
        }
        RewriteAction::RemoveHeader { name } => {
            let before = headers.len();
            headers.retain(|h| !h.name.eq_ignore_ascii_case(name));
            headers.len() != before
        }
        _ => false,
    }
}

pub fn apply_rewrite_to_body(body_text: &str, action: &RewriteAction) -> Option<String> {
    match action {
        RewriteAction::ReplaceBodyRegex {
            pattern,
            replacement,
        } => {
            let re = Regex::new(pattern).ok()?;
            let replaced = re.replace_all(body_text, replacement.as_str());
            if replaced != body_text {
                Some(replaced.into_owned())
            } else {
                None
            }
        }
        RewriteAction::SetJsonPath { path, json_value } => {
            let mut root: Value = serde_json::from_str(body_text).ok()?;
            let val: Value = serde_json::from_str(json_value)
                .unwrap_or_else(|_| Value::String(json_value.clone()));
            if json_path_set(&mut root, path, val) {
                serde_json::to_string(&root).ok()
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Case-insensitive glob matcher supporting `*` and `?`.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p = pattern.trim().to_ascii_lowercase();
    if p.is_empty() || p == "*" {
        return true;
    }
    let t = text.to_ascii_lowercase();
    let p_bytes = p.as_bytes();
    let t_bytes = t.as_bytes();
    let (mut pi, mut ti) = (0, 0);
    let (mut star_p, mut star_t) = (None, 0);

    while ti < t_bytes.len() {
        if pi < p_bytes.len() && (p_bytes[pi] == b'?' || p_bytes[pi] == t_bytes[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p_bytes.len() && p_bytes[pi] == b'*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p_bytes.len() && p_bytes[pi] == b'*' {
        pi += 1;
    }
    pi == p_bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matching_cases() {
        assert!(wildcard_match("*.example.com", "api.example.com"));
        assert!(!wildcard_match("*.example.com", "example.org"));
        assert!(wildcard_match(
            "https://api.example.com/v1/*",
            "https://api.example.com/v1/users?id=1"
        ));
    }

    #[test]
    fn method_and_exclude_matching_works() {
        assert!(method_matches(None, "GET"));
        assert!(method_matches(Some("GET,POST"), "post"));
        assert!(!method_matches(Some("GET,POST"), "DELETE"));
        assert!(!method_matches(Some("!OPTIONS"), "OPTIONS"));
        assert!(method_matches(Some("!OPTIONS"), "POST"));
        assert!(!method_matches(Some("!OPTIONS,HEAD"), "HEAD"));

        assert!(url_matches_with_exclude(
            "*api.example.com/*",
            "*/health*,*.png",
            "https://api.example.com/v1/users"
        ));
        assert!(!url_matches_with_exclude(
            "*api.example.com/*",
            "*/health*,*.png",
            "https://api.example.com/v1/healthz"
        ));
        assert!(!url_matches_with_exclude(
            "*api.example.com/*",
            "*/health*,*.png",
            "https://api.example.com/logo.png"
        ));
    }

    #[test]
    fn jsonpath_rewrite_updates_body() {
        let out = apply_rewrite_to_body(
            r#"{"ok":true,"tier":"free"}"#,
            &RewriteAction::SetJsonPath {
                path: "$.tier".into(),
                json_value: r#""pro""#.into(),
            },
        )
        .unwrap();
        assert!(out.contains(r#""tier":"pro""#));
    }
}
