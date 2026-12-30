use tapline_core::{Language, QuickFilter, ThemePreset};

/// Returns the Simplified Chinese or English string based on active language.
#[inline]
pub fn tr(lang: Language, zh: &'static str, en: &'static str) -> &'static str {
    match lang {
        Language::ZhCn => zh,
        Language::EnUs => en,
    }
}

pub fn quick_filter_label(lang: Language, qf: QuickFilter) -> &'static str {
    match (lang, qf) {
        (Language::ZhCn, QuickFilter::All) => "全部",
        (Language::ZhCn, QuickFilter::Json) => "JSON",
        (Language::ZhCn, QuickFilter::Sse) => "SSE / AI",
        (Language::ZhCn, QuickFilter::WebSocket) => "WS",
        (Language::ZhCn, QuickFilter::Html) => "HTML",
        (Language::ZhCn, QuickFilter::Errors) => "错误",
        (Language::ZhCn, QuickFilter::Slow) => "慢请求 (>1s)",
        (Language::ZhCn, QuickFilter::Starred) => "星标",
        (Language::EnUs, other) => other.label(),
    }
}

pub fn theme_preset_name(lang: Language, preset: ThemePreset) -> &'static str {
    match (lang, preset) {
        (Language::ZhCn, ThemePreset::FluentDark) => "Fluent 深炭灰",
        (Language::ZhCn, ThemePreset::FluentLight) => "Fluent 极简浅白",
        (Language::ZhCn, ThemePreset::Obsidian) => "黑曜石极暗",
        (Language::ZhCn, ThemePreset::NordFrost) => "北欧冷霜",
        (Language::ZhCn, ThemePreset::TokyoDusk) => "东京暮蓝",
        (Language::ZhCn, ThemePreset::WarmPaper) => "暖纸护眼",
        (Language::EnUs, ThemePreset::FluentDark) => "Fluent Dark",
        (Language::EnUs, ThemePreset::FluentLight) => "Fluent Light",
        (Language::EnUs, ThemePreset::Obsidian) => "Obsidian",
        (Language::EnUs, ThemePreset::NordFrost) => "Nord Frost",
        (Language::EnUs, ThemePreset::TokyoDusk) => "Tokyo Dusk",
        (Language::EnUs, ThemePreset::WarmPaper) => "Warm Paper",
    }
}

pub fn theme_preset_desc(lang: Language, preset: ThemePreset) -> &'static str {
    match (lang, preset) {
        (Language::ZhCn, ThemePreset::FluentDark) => "Windows 11 原生炭灰分层质感",
        (Language::ZhCn, ThemePreset::FluentLight) => "通透柔灰画布与纯白悬浮卡片",
        (Language::ZhCn, ThemePreset::Obsidian) => "极致低亮度黑曜石，OLED 友好",
        (Language::ZhCn, ThemePreset::NordFrost) => "冰川青灰低疲劳经典深色",
        (Language::ZhCn, ThemePreset::TokyoDusk) => "温润暮蓝与柔和代码语义色",
        (Language::ZhCn, ThemePreset::WarmPaper) => "低蓝光暖米纸面，白天久看护眼",
        (Language::EnUs, ThemePreset::FluentDark) => "Native Windows 11 charcoal layers",
        (Language::EnUs, ThemePreset::FluentLight) => "Crisp soft canvas & floating white cards",
        (Language::EnUs, ThemePreset::Obsidian) => "Deep obsidian dark, OLED friendly",
        (Language::EnUs, ThemePreset::NordFrost) => "Calm arctic slate & frost blue",
        (Language::EnUs, ThemePreset::TokyoDusk) => "Refined indigo dusk & soft syntax hues",
        (Language::EnUs, ThemePreset::WarmPaper) => "Warm paper light, gentle on eyes",
    }
}
