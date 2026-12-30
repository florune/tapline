//! Tapline Windows 11 Fluent Design token & multi-theme engine (inspired by Arke & Argus).
//!
//! Supports 6 curated light/dark palettes, Windows System Accent & 8 custom accent swatches,
//! adjustable density (Compact/Standard/Comfortable), corner styles, and JSON syntax tokens.

use std::sync::{Arc, OnceLock};

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, FontFeatures, FontWeight, Hsla, Pixels, SharedString, Styled, Window, px, rgb, rgba};
use tapline_core::{AccentChoice, AppearanceConfig, CornerStyle, RowDensity, ThemePreset};
use tapline_win::{is_windows_dark_mode, read_windows_accent_rgb};

pub const UI_FONT: &str = "Segoe UI Variable Text";
pub const MONO_FONT: &str = "Cascadia Mono";

pub const FS_11: Pixels = px(11.0);
pub const FS_12: Pixels = px(12.0);
pub const FS_13: Pixels = px(13.0);
pub const FS_14: Pixels = px(14.0);

pub const R_4: Pixels = px(4.0);
pub const R_6: Pixels = px(6.0);
pub const R_8: Pixels = px(8.0);
pub const R_PILL: Pixels = px(999.0);

pub const TITLE_BAR_H: Pixels = px(44.0);
pub const STATUS_BAR_H: Pixels = px(26.0);

pub const WEIGHT_MEDIUM: FontWeight = FontWeight::MEDIUM;
pub const WEIGHT_SEMIBOLD: FontWeight = FontWeight::SEMIBOLD;

/// 8 curated accent color swatches: (label_zh, label_en, dark_rgb, light_rgb)
pub const ACCENT_SWATCHES: &[(&str, &str, u32, u32)] = &[
    ("天空蓝", "Sky", 0x4cc2ff, 0x0067c0),
    ("翡翠绿", "Emerald", 0x34d399, 0x059669),
    ("星云紫", "Violet", 0xa78bfa, 0x7c3aed),
    ("珊瑚橙", "Coral", 0xfb923c, 0xd95f18),
    ("玫瑰红", "Rose", 0xfb7185, 0xd62849),
    ("青碧", "Teal", 0x2dd4bf, 0x0d8a7e),
    ("琥珀金", "Amber", 0xfbbf24, 0xb87400),
    ("靛蓝", "Indigo", 0x818cf8, 0x4f46e5),
];

pub fn tabular_features() -> FontFeatures {
    static FEAT: OnceLock<FontFeatures> = OnceLock::new();
    FEAT.get_or_init(|| FontFeatures(Arc::new(vec![("tnum".to_string(), 1)])))
        .clone()
}

pub trait TaplineFont: Styled + Sized {
    fn ui_text(mut self) -> Self {
        let ts = self.text_style();
        ts.font_family = Some(SharedString::from(UI_FONT));
        ts.font_features = Some(tabular_features());
        self
    }

    fn mono_text(mut self) -> Self {
        let ts = self.text_style();
        ts.font_family = Some(SharedString::from(MONO_FONT));
        ts.font_features = Some(tabular_features());
        self
    }
}

impl<T: Styled> TaplineFont for T {}

#[derive(Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub canvas: Hsla,
    pub surface: Hsla,
    pub surface_raised: Hsla,
    pub control: Hsla,
    pub control_hover: Hsla,
    pub control_active: Hsla,
    pub stroke: Hsla,
    pub stroke_strong: Hsla,
    pub ink: Hsla,
    pub ink_2: Hsla,
    pub ink_3: Hsla,
    pub row_hover: Hsla,
    pub row_selected: Hsla,
    pub row_alt: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub success: Hsla,
    pub success_soft: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub info: Hsla,
    pub info_soft: Hsla,
    pub purple: Hsla,
    pub purple_soft: Hsla,
    pub close_red: Hsla,
    pub flyout: Hsla,
    // JSON syntax highlighting tokens
    pub syn_key: Hsla,
    pub syn_string: Hsla,
    pub syn_number: Hsla,
    pub syn_bool: Hsla,
    pub syn_punct: Hsla,
    // Dynamic visual metrics
    pub row_height: Pixels,
    pub card_radius: Pixels,
    pub control_radius: Pixels,
    pub ui_fs: Pixels,
    pub mono_fs: Pixels,
    pub show_zebra: bool,
    pub show_latency_bar: bool,
}

pub fn effective_preset(cfg: &AppearanceConfig) -> ThemePreset {
    if cfg.follow_system_theme {
        if is_windows_dark_mode() {
            ThemePreset::FluentDark
        } else {
            ThemePreset::FluentLight
        }
    } else {
        cfg.theme_preset
    }
}

impl Palette {
    pub fn from_appearance(cfg: &AppearanceConfig) -> Self {
        let preset = effective_preset(cfg);
        let mut p = Self::for_preset(preset);

        // Apply accent override
        let accent_override: Option<Hsla> = match cfg.accent {
            AccentChoice::PresetDefault => None,
            AccentChoice::WindowsSystem => read_windows_accent_rgb().map(|c| {
                let mut h: Hsla = rgb(c).into();
                // Keep legibility in dark vs light mode (like Arke's accent_for)
                if p.is_dark && h.l < 0.56 {
                    h.l = 0.65;
                } else if !p.is_dark && h.l > 0.52 {
                    h.l = 0.40;
                }
                h
            }),
            AccentChoice::Custom(raw) => {
                // Match swatch pair if it corresponds to one of our curated swatches
                if let Some(&(_, _, d, l)) = ACCENT_SWATCHES.iter().find(|s| s.2 == raw || s.3 == raw) {
                    Some(rgb(if p.is_dark { d } else { l }).into())
                } else {
                    Some(rgb(raw).into())
                }
            }
        };

        if let Some(acc) = accent_override {
            p.accent = acc;
            p.row_selected = acc.opacity(if p.is_dark { 0.16 } else { 0.12 });
            p.on_accent = if acc.l > 0.62 {
                rgb(0x0b1622).into()
            } else {
                rgb(0xffffff).into()
            };
        }

        p.row_height = match cfg.density {
            RowDensity::Compact => px(34.0),
            RowDensity::Standard => px(42.0),
            RowDensity::Comfortable => px(48.0),
        };
        p.card_radius = match cfg.corner_style {
            CornerStyle::Rounded => px(8.0),
            CornerStyle::Subtle => px(4.0),
            CornerStyle::Sharp => px(0.0),
        };
        p.control_radius = match cfg.corner_style {
            CornerStyle::Rounded => px(6.0),
            CornerStyle::Subtle => px(4.0),
            CornerStyle::Sharp => px(2.0),
        };
        p.ui_fs = px(cfg.ui_font_size.clamp(11, 16) as f32);
        p.mono_fs = px(cfg.mono_font_size.clamp(10, 16) as f32);
        p.show_zebra = cfg.show_zebra;
        p.show_latency_bar = cfg.show_latency_bar;
        p
    }

    pub fn for_preset(preset: ThemePreset) -> Self {
        match preset {
            ThemePreset::FluentDark => {
                let accent: Hsla = rgb(0x4cc2ff).into();
                Self {
                    is_dark: true,
                    canvas: rgb(0x202020).into(),
                    surface: rgb(0x27272a).into(),
                    surface_raised: rgb(0x2e2e33).into(),
                    control: rgba(0xffffff10).into(),
                    control_hover: rgba(0xffffff1a).into(),
                    control_active: rgba(0xffffff24).into(),
                    stroke: rgba(0xffffff14).into(),
                    stroke_strong: rgba(0xffffff24).into(),
                    ink: rgb(0xf1f2f6).into(),
                    ink_2: rgb(0xa9adbb).into(),
                    ink_3: rgb(0x707485).into(),
                    row_hover: rgba(0xffffff0c).into(),
                    row_selected: accent.opacity(0.16),
                    row_alt: rgba(0xffffff05).into(),
                    accent,
                    on_accent: rgb(0x00213b).into(),
                    success: rgb(0x4fd18b).into(),
                    success_soft: Hsla::from(rgb(0x4fd18b)).opacity(0.14),
                    warning: rgb(0xf4b446).into(),
                    warning_soft: Hsla::from(rgb(0xf4b446)).opacity(0.15),
                    danger: rgb(0xff6a5c).into(),
                    danger_soft: Hsla::from(rgb(0xff6a5c)).opacity(0.15),
                    info: rgb(0x4cc2ff).into(),
                    info_soft: Hsla::from(rgb(0x4cc2ff)).opacity(0.14),
                    purple: rgb(0xb69cff).into(),
                    purple_soft: Hsla::from(rgb(0xb69cff)).opacity(0.16),
                    close_red: rgb(0xc42b1c).into(),
                    flyout: rgb(0x2b2c32).into(),
                    syn_key: rgb(0x7cc9ff).into(),
                    syn_string: rgb(0x8be29f).into(),
                    syn_number: rgb(0xf7bd7a).into(),
                    syn_bool: rgb(0xc9a7ff).into(),
                    syn_punct: rgb(0x8c92a4).into(),
                    row_height: px(30.0),
                    card_radius: R_8,
                    control_radius: R_6,
                    ui_fs: FS_13,
                    mono_fs: FS_12,
                    show_zebra: true,
                    show_latency_bar: true,
                }
            }
            ThemePreset::FluentLight => {
                let accent: Hsla = rgb(0x0067c0).into();
                Self {
                    is_dark: false,
                    canvas: rgb(0xf3f3f3).into(),
                    surface: rgb(0xfbfbfc).into(),
                    surface_raised: rgb(0xf2f4f7).into(),
                    control: rgba(0xffffffd8).into(),
                    control_hover: rgba(0x0000000b).into(),
                    control_active: rgba(0x00000014).into(),
                    stroke: rgba(0x00000014).into(),
                    stroke_strong: rgba(0x00000024).into(),
                    ink: rgb(0x1b1c22).into(),
                    ink_2: rgb(0x555967).into(),
                    ink_3: rgb(0x868a98).into(),
                    row_hover: rgba(0x00000008).into(),
                    row_selected: accent.opacity(0.12),
                    row_alt: rgba(0x00000004).into(),
                    accent,
                    on_accent: rgb(0xffffff).into(),
                    success: rgb(0x13854e).into(),
                    success_soft: Hsla::from(rgb(0x13854e)).opacity(0.12),
                    warning: rgb(0xb36b00).into(),
                    warning_soft: Hsla::from(rgb(0xb36b00)).opacity(0.13),
                    danger: rgb(0xc42b1c).into(),
                    danger_soft: Hsla::from(rgb(0xc42b1c)).opacity(0.12),
                    info: rgb(0x0067c0).into(),
                    info_soft: Hsla::from(rgb(0x0067c0)).opacity(0.12),
                    purple: rgb(0x6d41d8).into(),
                    purple_soft: Hsla::from(rgb(0x6d41d8)).opacity(0.12),
                    close_red: rgb(0xc42b1c).into(),
                    flyout: rgb(0xffffff).into(),
                    syn_key: rgb(0x0550ae).into(),
                    syn_string: rgb(0x116329).into(),
                    syn_number: rgb(0x9a4d00).into(),
                    syn_bool: rgb(0x7c3aed).into(),
                    syn_punct: rgb(0x6e7781).into(),
                    row_height: px(30.0),
                    card_radius: R_8,
                    control_radius: R_6,
                    ui_fs: FS_13,
                    mono_fs: FS_12,
                    show_zebra: true,
                    show_latency_bar: true,
                }
            }
            ThemePreset::Obsidian => {
                let accent: Hsla = rgb(0x38bdf8).into();
                Self {
                    is_dark: true,
                    canvas: rgb(0x111113).into(),
                    surface: rgb(0x18181b).into(),
                    surface_raised: rgb(0x1f1f24).into(),
                    control: rgba(0xffffff0e).into(),
                    control_hover: rgba(0xffffff16).into(),
                    control_active: rgba(0xffffff20).into(),
                    stroke: rgba(0xffffff12).into(),
                    stroke_strong: rgba(0xffffff22).into(),
                    ink: rgb(0xf4f4f5).into(),
                    ink_2: rgb(0xa1a1aa).into(),
                    ink_3: rgb(0x676773).into(),
                    row_hover: rgba(0xffffff0a).into(),
                    row_selected: accent.opacity(0.16),
                    row_alt: rgba(0xffffff04).into(),
                    accent,
                    on_accent: rgb(0x031926).into(),
                    success: rgb(0x34d399).into(),
                    success_soft: Hsla::from(rgb(0x34d399)).opacity(0.14),
                    warning: rgb(0xfbbf24).into(),
                    warning_soft: Hsla::from(rgb(0xfbbf24)).opacity(0.15),
                    danger: rgb(0xfb7185).into(),
                    danger_soft: Hsla::from(rgb(0xfb7185)).opacity(0.15),
                    info: rgb(0x38bdf8).into(),
                    info_soft: Hsla::from(rgb(0x38bdf8)).opacity(0.14),
                    purple: rgb(0xc084fc).into(),
                    purple_soft: Hsla::from(rgb(0xc084fc)).opacity(0.16),
                    close_red: rgb(0xc42b1c).into(),
                    flyout: rgb(0x1c1c21).into(),
                    syn_key: rgb(0x67e8f9).into(),
                    syn_string: rgb(0x6ee7b7).into(),
                    syn_number: rgb(0xfdba74).into(),
                    syn_bool: rgb(0xd8b4fe).into(),
                    syn_punct: rgb(0x71717a).into(),
                    row_height: px(30.0),
                    card_radius: R_8,
                    control_radius: R_6,
                    ui_fs: FS_13,
                    mono_fs: FS_12,
                    show_zebra: true,
                    show_latency_bar: true,
                }
            }
            ThemePreset::NordFrost => {
                let accent: Hsla = rgb(0x88c0d0).into();
                Self {
                    is_dark: true,
                    canvas: rgb(0x242933).into(),
                    surface: rgb(0x2e3440).into(),
                    surface_raised: rgb(0x353c4a).into(),
                    control: rgba(0xebeff610).into(),
                    control_hover: rgba(0xebeff61a).into(),
                    control_active: rgba(0xebeff624).into(),
                    stroke: rgba(0xd8dee916).into(),
                    stroke_strong: rgba(0xd8dee926).into(),
                    ink: rgb(0xeceff4).into(),
                    ink_2: rgb(0xb8c2d1).into(),
                    ink_3: rgb(0x7c879b).into(),
                    row_hover: rgba(0xd8dee90d).into(),
                    row_selected: accent.opacity(0.18),
                    row_alt: rgba(0xd8dee905).into(),
                    accent,
                    on_accent: rgb(0x1c2530).into(),
                    success: rgb(0xa3be8c).into(),
                    success_soft: Hsla::from(rgb(0xa3be8c)).opacity(0.16),
                    warning: rgb(0xebcb8b).into(),
                    warning_soft: Hsla::from(rgb(0xebcb8b)).opacity(0.16),
                    danger: rgb(0xbf616a).into(),
                    danger_soft: Hsla::from(rgb(0xbf616a)).opacity(0.20),
                    info: rgb(0x88c0d0).into(),
                    info_soft: Hsla::from(rgb(0x88c0d0)).opacity(0.16),
                    purple: rgb(0xb48ead).into(),
                    purple_soft: Hsla::from(rgb(0xb48ead)).opacity(0.18),
                    close_red: rgb(0xbf616a).into(),
                    flyout: rgb(0x323946).into(),
                    syn_key: rgb(0x88c0d0).into(),
                    syn_string: rgb(0xa3be8c).into(),
                    syn_number: rgb(0xd08770).into(),
                    syn_bool: rgb(0xb48ead).into(),
                    syn_punct: rgb(0x8a95a8).into(),
                    row_height: px(30.0),
                    card_radius: R_8,
                    control_radius: R_6,
                    ui_fs: FS_13,
                    mono_fs: FS_12,
                    show_zebra: true,
                    show_latency_bar: true,
                }
            }
            ThemePreset::TokyoDusk => {
                let accent: Hsla = rgb(0x7aa2f7).into();
                Self {
                    is_dark: true,
                    canvas: rgb(0x161722).into(),
                    surface: rgb(0x1e2030).into(),
                    surface_raised: rgb(0x25283d).into(),
                    control: rgba(0xc0caf510).into(),
                    control_hover: rgba(0xc0caf51a).into(),
                    control_active: rgba(0xc0caf524).into(),
                    stroke: rgba(0xc0caf515).into(),
                    stroke_strong: rgba(0xc0caf526).into(),
                    ink: rgb(0xd8e0ff).into(),
                    ink_2: rgb(0x9aa5ce).into(),
                    ink_3: rgb(0x636da6).into(),
                    row_hover: rgba(0xc0caf50c).into(),
                    row_selected: accent.opacity(0.18),
                    row_alt: rgba(0xc0caf505).into(),
                    accent,
                    on_accent: rgb(0x101524).into(),
                    success: rgb(0x73daca).into(),
                    success_soft: Hsla::from(rgb(0x73daca)).opacity(0.15),
                    warning: rgb(0xe0af68).into(),
                    warning_soft: Hsla::from(rgb(0xe0af68)).opacity(0.15),
                    danger: rgb(0xf7768e).into(),
                    danger_soft: Hsla::from(rgb(0xf7768e)).opacity(0.16),
                    info: rgb(0x7dcfff).into(),
                    info_soft: Hsla::from(rgb(0x7dcfff)).opacity(0.15),
                    purple: rgb(0xbb9af7).into(),
                    purple_soft: Hsla::from(rgb(0xbb9af7)).opacity(0.16),
                    close_red: rgb(0xc42b1c).into(),
                    flyout: rgb(0x23263a).into(),
                    syn_key: rgb(0x7dcfff).into(),
                    syn_string: rgb(0x9ece6a).into(),
                    syn_number: rgb(0xff9e64).into(),
                    syn_bool: rgb(0xbb9af7).into(),
                    syn_punct: rgb(0x7b85b8).into(),
                    row_height: px(30.0),
                    card_radius: R_8,
                    control_radius: R_6,
                    ui_fs: FS_13,
                    mono_fs: FS_12,
                    show_zebra: true,
                    show_latency_bar: true,
                }
            }
            ThemePreset::WarmPaper => {
                let accent: Hsla = rgb(0x1c7c6c).into();
                Self {
                    is_dark: false,
                    canvas: rgb(0xf2eee6).into(),
                    surface: rgb(0xfdfbf7).into(),
                    surface_raised: rgb(0xf5f1e8).into(),
                    control: rgba(0x3a2e1e0c).into(),
                    control_hover: rgba(0x3a2e1e14).into(),
                    control_active: rgba(0x3a2e1e1f).into(),
                    stroke: rgba(0x3a2e1e16).into(),
                    stroke_strong: rgba(0x3a2e1e26).into(),
                    ink: rgb(0x2b2620).into(),
                    ink_2: rgb(0x635b50).into(),
                    ink_3: rgb(0x948b7e).into(),
                    row_hover: rgba(0x3a2e1e0a).into(),
                    row_selected: accent.opacity(0.13),
                    row_alt: rgba(0x3a2e1e05).into(),
                    accent,
                    on_accent: rgb(0xffffff).into(),
                    success: rgb(0x1f7a4c).into(),
                    success_soft: Hsla::from(rgb(0x1f7a4c)).opacity(0.12),
                    warning: rgb(0xb36800).into(),
                    warning_soft: Hsla::from(rgb(0xb36800)).opacity(0.13),
                    danger: rgb(0xb83227).into(),
                    danger_soft: Hsla::from(rgb(0xb83227)).opacity(0.12),
                    info: rgb(0x1d6896).into(),
                    info_soft: Hsla::from(rgb(0x1d6896)).opacity(0.12),
                    purple: rgb(0x7549a6).into(),
                    purple_soft: Hsla::from(rgb(0x7549a6)).opacity(0.12),
                    close_red: rgb(0xc42b1c).into(),
                    flyout: rgb(0xfefcf8).into(),
                    syn_key: rgb(0x1d5f8a).into(),
                    syn_string: rgb(0x256d3d).into(),
                    syn_number: rgb(0xa34e0a).into(),
                    syn_bool: rgb(0x7549a6).into(),
                    syn_punct: rgb(0x82796c).into(),
                    row_height: px(30.0),
                    card_radius: R_8,
                    control_radius: R_6,
                    ui_fs: FS_13,
                    mono_fs: FS_12,
                    show_zebra: true,
                    show_latency_bar: true,
                }
            }
        }
    }

    pub fn method_colors(&self, method: &str) -> (Hsla, Hsla) {
        match method {
            "GET" | "HEAD" | "OPTIONS" => (self.info, self.info_soft),
            "POST" => (self.success, self.success_soft),
            "PUT" | "PATCH" => (self.warning, self.warning_soft),
            "DELETE" => (self.danger, self.danger_soft),
            "CONNECT" | "TLS" => (self.purple, self.purple_soft),
            _ => (self.ink_2, self.control),
        }
    }

    pub fn status_colors(&self, status: Option<u16>, is_failed: bool) -> (Hsla, Hsla) {
        if is_failed {
            return (self.danger, self.danger_soft);
        }
        match status {
            Some(100..=199) => (self.purple, self.purple_soft),
            Some(200..=299) => (self.success, self.success_soft),
            Some(300..=399) => (self.info, self.info_soft),
            Some(400..=499) => (self.warning, self.warning_soft),
            Some(500..=599) => (self.danger, self.danger_soft),
            _ => (self.ink_3, self.control),
        }
    }
}

pub fn apply_appearance(cfg: &AppearanceConfig, window: Option<&mut Window>, cx: &mut App) {
    let p = Palette::from_appearance(cfg);
    let mode = if p.is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, window, cx);
    let theme = Theme::global_mut(cx);
    theme.colors.background = p.canvas;
    theme.colors.foreground = p.ink;
    theme.colors.primary = p.accent;
    theme.colors.primary_foreground = p.on_accent;
    theme.colors.secondary = p.control;
    theme.colors.secondary_hover = p.control_hover;
    theme.colors.secondary_active = p.control_active;
    theme.colors.secondary_foreground = p.ink;
    theme.colors.muted = p.surface_raised;
    theme.colors.muted_foreground = p.ink_2;
    theme.colors.border = p.stroke;
    theme.colors.input = p.stroke_strong;
    theme.colors.popover = p.flyout;
    theme.colors.popover_foreground = p.ink;
    theme.colors.list = p.surface;
    theme.colors.list_hover = p.row_hover;
    theme.colors.list_active = p.row_selected;
    theme.colors.list_active_border = p.accent;
    theme.colors.title_bar = p.canvas;
    theme.colors.title_bar_border = p.stroke;
    theme.colors.danger = p.close_red;
    theme.colors.danger_foreground = rgb(0xffffff).into();
    theme.radius = p.control_radius;
    theme.radius_lg = p.card_radius;
    theme.font_family = SharedString::from(UI_FONT);
    theme.mono_font_family = SharedString::from(MONO_FONT);
    theme.font_size = p.ui_fs;
    theme.mono_font_size = p.mono_fs;
}
