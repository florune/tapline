use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::body::DEFAULT_SPILL_THRESHOLD;
use crate::rules::RuleSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Language {
    #[default]
    ZhCn,
    EnUs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemePref {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemePreset {
    #[default]
    FluentDark,
    FluentLight,
    Obsidian,
    NordFrost,
    TokyoDusk,
    WarmPaper,
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 6] = [
        ThemePreset::FluentDark,
        ThemePreset::FluentLight,
        ThemePreset::Obsidian,
        ThemePreset::NordFrost,
        ThemePreset::TokyoDusk,
        ThemePreset::WarmPaper,
    ];

    pub fn is_dark(self) -> bool {
        !matches!(self, ThemePreset::FluentLight | ThemePreset::WarmPaper)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AccentChoice {
    #[default]
    PresetDefault,
    WindowsSystem,
    Custom(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RowDensity {
    Compact,
    #[default]
    Standard,
    Comfortable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CornerStyle {
    #[default]
    Rounded,
    Subtle,
    Sharp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub language: Language,
    pub follow_system_theme: bool,
    pub theme_preset: ThemePreset,
    pub accent: AccentChoice,
    pub density: RowDensity,
    pub corner_style: CornerStyle,
    pub ui_font_size: u8,
    pub mono_font_size: u8,
    pub show_zebra: bool,
    pub show_latency_bar: bool,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            language: Language::ZhCn,
            follow_system_theme: false,
            theme_preset: ThemePreset::FluentDark,
            accent: AccentChoice::PresetDefault,
            density: RowDensity::Standard,
            corner_style: CornerStyle::Rounded,
            ui_font_size: 13,
            mono_font_size: 12,
            show_zebra: true,
            show_latency_bar: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LayoutMode {
    #[default]
    SplitRight,
    SplitBottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UpstreamMode {
    #[default]
    AutoDetect,
    Direct,
    ManualHttp,
    ManualSocks5,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UpstreamProxyConfig {
    pub mode: UpstreamMode,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    /// Hosts/CIDRs that bypass the upstream proxy (important for Clash TUN compatibility).
    pub bypass_list: Vec<String>,
}

impl Default for UpstreamProxyConfig {
    fn default() -> Self {
        Self {
            mode: UpstreamMode::AutoDetect,
            host: "127.0.0.1".into(),
            port: 7890,
            username: String::new(),
            password: String::new(),
            bypass_list: vec![
                "localhost".into(),
                "127.0.0.1".into(),
                "::1".into(),
                "*.local".into(),
                "10.*".into(),
                "192.168.*".into(),
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct McpConfig {
    /// Disabled by default for security.
    pub enabled: bool,
    pub port: u16,
    /// Automatically redact Authorization/Cookie/API keys in MCP responses.
    pub auto_redact: bool,
    /// Only allow read-only queries unless user explicitly opts in.
    pub allow_write: bool,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 19090,
            auto_redact: true,
            allow_write: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub port: u16,
    /// LAN access is disabled by default (bind 127.0.0.1 only).
    pub allow_lan: bool,
    pub ssl_decrypt_enabled: bool,
    pub strip_alt_svc: bool,
    pub capture_localhost: bool,
    pub ring_buffer_limit: usize,
    pub spill_threshold_bytes: usize,
    pub theme: ThemePref,
    pub appearance: AppearanceConfig,
    pub layout: LayoutMode,
    pub custom_header_column: Option<String>,
    pub external_editor: String,
    /// Hosts allowed to bypass strict upstream TLS cert verification (e.g. internal self-signed dev servers).
    pub insecure_upstream_hosts: Vec<String>,
    pub upstream: UpstreamProxyConfig,
    pub mcp: McpConfig,
    pub rules: RuleSet,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            port: 8899,
            allow_lan: false,
            ssl_decrypt_enabled: true,
            strip_alt_svc: true,
            capture_localhost: false,
            ring_buffer_limit: 5_000,
            spill_threshold_bytes: DEFAULT_SPILL_THRESHOLD,
            theme: ThemePref::Dark,
            appearance: AppearanceConfig::default(),
            layout: LayoutMode::SplitRight,
            custom_header_column: None,
            external_editor: "code".into(),
            insecure_upstream_hosts: Vec::new(),
            upstream: UpstreamProxyConfig::default(),
            mcp: McpConfig::default(),
            rules: RuleSet::default(),
        }
    }
}

fn is_dir_writable(dir: &std::path::Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".tapline-write-probe-{}", std::process::id()));
    match fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

impl AppConfig {
    pub fn data_dir() -> PathBuf {
        if let Some(custom) = std::env::var_os("TAPLINE_DATA_DIR")
            && !custom.is_empty()
        {
            return PathBuf::from(custom);
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let candidate = PathBuf::from(local).join("Tapline");
            if is_dir_writable(&candidate) {
                return candidate;
            }
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let portable = dir.join("tapline-data");
            if is_dir_writable(&portable) {
                return portable;
            }
        }
        let fallback = std::env::temp_dir().join("Tapline");
        let _ = fs::create_dir_all(&fallback);
        fallback
    }

    pub fn config_path() -> PathBuf {
        Self::data_dir().join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(cfg) = serde_json::from_str::<AppConfig>(raw.trim_start_matches('\u{feff}'))
        {
            return cfg;
        }
        Self::default()
    }

    pub fn save(&self) -> Result<()> {
        let dir = Self::data_dir();
        fs::create_dir_all(&dir)?;
        let json = serde_json::to_string_pretty(self)?;
        fs::write(Self::config_path(), json)?;
        Ok(())
    }
}
