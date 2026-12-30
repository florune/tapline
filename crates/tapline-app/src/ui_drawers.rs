use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tapline_core::body::decode_body;
use tapline_core::codec::{
    base64_decode, base64_encode, decode_jwt, decode_timestamp, to_curl, to_fetch_js, to_go_http,
    to_python_requests, unicode_unescape, url_decode, url_encode,
};
use tapline_core::{
    AccentChoice, BlockRule, BreakpointPhase, BreakpointRule, CornerStyle, DiffLine, DiffTag,
    Language, MapLocalRule, MapRemoteRule, RewriteAction, RewriteRule, RewriteTarget, RowDensity,
    SslBypassRule, ThemePreset, ThrottleRule, UpstreamMode, diff_records,
};
use tapline_win::env_setup_snippets;

use crate::app::{ActiveDrawer, CodeExportLang, CodecMode, MainPage, RuleTab, SettingsSection, TaplineApp};
use crate::assets::lucide;
use crate::i18n::{theme_preset_desc, theme_preset_name, tr};
use crate::theme::{
    ACCENT_SWATCHES, FS_11, FS_12, FS_14, Palette, R_4, R_6, R_PILL, STATUS_BAR_H, TITLE_BAR_H,
    TaplineFont, WEIGHT_MEDIUM, WEIGHT_SEMIBOLD, effective_preset,
};

impl TaplineApp {
    /// Right-side full-height docked slide-over panel for request-contextual actions
    /// (Edit & Replay, Diff, Code Export). Fixed full height — never jumps vertically.
    pub(crate) fn render_active_drawer(
        &self,
        p: Palette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let title = match self.drawer {
            ActiveDrawer::EditReplay => tr(lang, "编辑并重放请求", "Edit & Replay Request"),
            ActiveDrawer::Diff => tr(lang, "请求 / 响应 Diff 对比", "Request / Response Diff"),
            ActiveDrawer::CodeExport => tr(lang, "导出为代码片段", "Export Request as Code"),
            ActiveDrawer::None => "",
        };

        let body = match self.drawer {
            ActiveDrawer::EditReplay => self.render_replay_drawer(p, cx).into_any_element(),
            ActiveDrawer::Diff => self.render_diff_drawer(p, cx).into_any_element(),
            ActiveDrawer::CodeExport => self.render_code_export_drawer(p, cx).into_any_element(),
            ActiveDrawer::None => div().into_any_element(),
        };

        let panel_w = match self.drawer {
            ActiveDrawer::Diff => px(780.0),
            ActiveDrawer::EditReplay => px(640.0),
            _ => px(580.0),
        };

        div()
            .id("drawer-scrim")
            .absolute()
            .top(TITLE_BAR_H)
            .bottom(STATUS_BAR_H)
            .left(px(0.0))
            .right(px(0.0))
            .bg(rgba(0x00000044))
            .flex()
            .justify_end()
            .on_click(cx.listener(|this, _, _, cx| {
                this.drawer = ActiveDrawer::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("drawer-card")
                    .w(panel_w)
                    .max_w_full()
                    .h_full()
                    .bg(p.flyout)
                    .border_l_1()
                    .border_color(p.stroke_strong)
                    .shadow_2xl()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(44.0))
                            .px(px(16.0))
                            .border_b_1()
                            .border_color(p.stroke)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(FS_14)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id("drawer-close")
                                    .size(px(26.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.control_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.drawer = ActiveDrawer::None;
                                        cx.notify();
                                    }))
                                    .child(lucide("x").xsmall().text_color(p.ink_2)),
                            ),
                    )
                    .child(
                        div()
                            .id("drawer-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(16.0))
                            .child(body),
                    ),
            )
    }

    // ------------------------------------------------------------------
    // Full-Window Pages (Zero Modal Jumping — Native Windows 11 Craft)
    // ------------------------------------------------------------------
    pub(crate) fn render_rules_page(
        &self,
        p: Palette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let rules = self.backend.proxy_state.config.read().rules.clone();
        let tab = self.rule_tab;

        let nav_items: [(RuleTab, &'static str, &'static str, usize); 7] = [
            (
                RuleTab::MapLocal,
                "file-code",
                tr(lang, "本地 Mock", "Map Local"),
                rules.map_local.iter().filter(|r| r.enabled).count(),
            ),
            (
                RuleTab::MapRemote,
                "arrow-right-left",
                tr(lang, "线上转本地", "Map Remote"),
                rules.map_remote.iter().filter(|r| r.enabled).count(),
            ),
            (
                RuleTab::Rewrite,
                "wand-sparkles",
                tr(lang, "修改请求 / 响应", "Rewrite"),
                rules.rewrites.iter().filter(|r| r.enabled).count(),
            ),
            (
                RuleTab::Breakpoints,
                "circle-pause",
                tr(lang, "断点拦截", "Breakpoints"),
                rules.breakpoints.iter().filter(|r| r.enabled).count(),
            ),
            (
                RuleTab::Block,
                "ban",
                tr(lang, "屏蔽请求", "Block Request"),
                rules.blocks.iter().filter(|r| r.enabled).count(),
            ),
            (
                RuleTab::Throttle,
                "gauge",
                tr(lang, "弱网模拟", "Throttle"),
                rules.throttles.iter().filter(|r| r.enabled).count(),
            ),
            (
                RuleTab::SslBypass,
                "shield-off",
                tr(lang, "跳过 HTTPS 解密", "SSL Bypass"),
                rules.ssl_bypass.iter().filter(|r| r.enabled).count(),
            ),
        ];

        let heading = match tab {
            RuleTab::MapLocal => tr(lang, "本地 Mock（Map Local）", "Map Local (Mock)"),
            RuleTab::MapRemote => tr(lang, "线上转本地（Map Remote）", "Map Remote"),
            RuleTab::Rewrite => tr(lang, "修改请求 / 响应（Rewrite）", "Rewrite Rules"),
            RuleTab::Breakpoints => tr(lang, "断点拦截（Breakpoints）", "Breakpoints"),
            RuleTab::Block => tr(lang, "屏蔽请求（Block）", "Block Requests"),
            RuleTab::Throttle => tr(lang, "弱网模拟（Throttle）", "Network Throttle"),
            RuleTab::SslBypass => tr(lang, "跳过 HTTPS 解密（SSL Bypass）", "SSL Passthrough"),
        };

        div()
            .size_full()
            .rounded(p.card_radius)
            .bg(p.surface)
            .border_1()
            .border_color(p.stroke)
            .flex()
            .overflow_hidden()
            // Left Fixed Category Rail (212px)
            .child(
                div()
                    .w(px(212.0))
                    .flex_shrink_0()
                    .h_full()
                    .p(px(12.0))
                    .bg(p.surface_raised)
                    .border_r_1()
                    .border_color(p.stroke)
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .px(px(10.0))
                                    .pb(px(6.0))
                                    .text_size(FS_11)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink_3)
                                    .child(tr(lang, "规则分类", "RULE TYPES")),
                            )
                            .children(nav_items.into_iter().enumerate().map(
                                |(ix, (rt, icon, label, cnt))| {
                                    let active = rt == tab;
                                    div()
                                        .id(("rnav", ix))
                                        .h(px(34.0))
                                        .px(px(10.0))
                                        .rounded(p.control_radius)
                                        .cursor_pointer()
                                        .relative()
                                        .bg(if active {
                                            p.row_selected
                                        } else {
                                            gpui_kit::transparent_black()
                                        })
                                        .hover(|s| s.bg(p.row_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.rule_tab = rt;
                                            cx.notify();
                                        }))
                                        .when(active, |el| {
                                            el.child(
                                                div()
                                                    .absolute()
                                                    .left(px(0.0))
                                                    .top(px(7.0))
                                                    .bottom(px(7.0))
                                                    .w(px(3.0))
                                                    .rounded(px(2.0))
                                                    .bg(p.accent),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .text_size(FS_12)
                                                .font_weight(if active {
                                                    WEIGHT_SEMIBOLD
                                                } else {
                                                    WEIGHT_MEDIUM
                                                })
                                                .text_color(if active { p.ink } else { p.ink_2 })
                                                .child(
                                                    lucide(icon)
                                                        .xsmall()
                                                        .text_color(if active {
                                                            p.accent
                                                        } else {
                                                            p.ink_3
                                                        }),
                                                )
                                                .child(label),
                                        )
                                        .when(cnt > 0, |el| {
                                            el.child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(px(999.0))
                                                    .bg(p.accent.opacity(0.18))
                                                    .mono_text()
                                                    .text_size(px(10.5))
                                                    .text_color(p.accent)
                                                    .child(cnt.to_string()),
                                            )
                                        })
                                },
                            )),
                    )
                    // Bottom Master Switch Card
                    .child(
                        div()
                            .id("rules-master-toggle")
                            .p(px(10.0))
                            .rounded(p.control_radius)
                            .cursor_pointer()
                            .bg(if rules.master_enabled {
                                p.success_soft
                            } else {
                                p.control
                            })
                            .border_1()
                            .border_color(if rules.master_enabled {
                                p.success.opacity(0.45)
                            } else {
                                p.stroke
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .on_click(cx.listener(|this, _, _, cx| {
                                {
                                    let mut cfg = this.backend.proxy_state.config.write();
                                    cfg.rules.master_enabled = !cfg.rules.master_enabled;
                                    let _ = cfg.save();
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(FS_12)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(if rules.master_enabled {
                                        p.success
                                    } else {
                                        p.ink_3
                                    })
                                    .child(
                                        div()
                                            .size(px(7.0))
                                            .rounded_full()
                                            .bg(if rules.master_enabled {
                                                p.success
                                            } else {
                                                p.ink_3
                                            }),
                                    )
                                    .child(if rules.master_enabled {
                                        tr(lang, "规则总开关：开", "Master: ON")
                                    } else {
                                        tr(lang, "规则总开关：关", "Master: OFF")
                                    }),
                            ),
                    ),
            )
            // Right Full-Height Scrollable Rules Workspace
            .child(
                div()
                    .id("rules-page-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px(px(28.0))
                    .py(px(22.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(900.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(heading),
                            )
                            .child(self.render_rules_drawer(p, cx)),
                    ),
            )
    }

    pub(crate) fn render_search_page(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        div()
            .size_full()
            .rounded(p.card_radius)
            .bg(p.surface)
            .border_1()
            .border_color(p.stroke)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("search-page-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(28.0))
                    .py(px(22.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(920.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(tr(lang, "全局搜包", "Global Search")),
                            )
                            .child(
                                div()
                                    .text_size(FS_12)
                                    .text_color(p.ink_3)
                                    .child(tr(
                                        lang,
                                        "跨所有已捕获请求的 URL、请求/响应头、请求/响应正文与 SSE 数据流进行全文或正则检索，点击命中项直接跳回该请求。",
                                        "Search across all captured URLs, headers, request/response bodies, and SSE streams. Click any match to jump straight to it.",
                                    )),
                            )
                            .child(self.render_search_drawer(p, cx)),
                    ),
            )
    }

    pub(crate) fn render_codec_page(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        div()
            .size_full()
            .rounded(p.card_radius)
            .bg(p.surface)
            .border_1()
            .border_color(p.stroke)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("codec-page-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(28.0))
                    .py(px(22.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(920.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(tr(lang, "快捷编解码与 JWT 解析", "Codec & JWT Workbench")),
                            )
                            .child(self.render_codec_drawer(p, cx)),
                    ),
            )
    }

    // ------------------------------------------------------------------
    // 0. Appearance, Language & Theme Studio (Arke / Argus caliber!)
    // ------------------------------------------------------------------
    fn render_appearance_drawer(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let ap = &self.appearance;
        let cur_preset = effective_preset(ap);

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            // 1. Language Switcher Card
            .child(settings_card(
                tr(lang, "界面语言 · Language", "Interface Language"),
                p,
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(FS_12)
                            .text_color(p.ink_2)
                            .child(tr(
                                lang,
                                "立即切换整个界面文案，无需重启软件。",
                                "Switch interface language immediately without restarting.",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(choice_pill(
                                "lang-zh",
                                "简体中文",
                                ap.language == Language::ZhCn,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.update_appearance(window, cx, |a| a.language = Language::ZhCn);
                                }),
                            ))
                            .child(choice_pill(
                                "lang-en",
                                "English",
                                ap.language == Language::EnUs,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.update_appearance(window, cx, |a| a.language = Language::EnUs);
                                }),
                            )),
                    ),
            ))
            // 2. Visual Theme Cards Grid (6 curated themes + Follow Windows)
            .child(settings_card(
                tr(lang, "配色主题", "Color Theme"),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(FS_12)
                                    .text_color(p.ink_2)
                                    .child(tr(
                                        lang,
                                        "精选 6 套高对比克制主题，兼顾长时间抓包可读性与 Windows 11 原生层次感。",
                                        "6 curated low-fatigue themes crafted for Windows 11 clarity.",
                                    )),
                            )
                            .child(toggle_chip(
                                "ap-follow-sys",
                                tr(lang, "跟随系统深浅色", "Follow Windows Theme"),
                                ap.follow_system_theme,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.update_appearance(window, cx, |a| {
                                        a.follow_system_theme = !a.follow_system_theme;
                                    });
                                }),
                            )),
                    )
                    // 3 x 2 visual theme preview grid
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(10.0))
                            .children(ThemePreset::ALL.into_iter().enumerate().map(|(ix, preset)| {
                                let preview = Palette::for_preset(preset);
                                let selected = !ap.follow_system_theme && cur_preset == preset;
                                div()
                                    .id(("theme-card", ix))
                                    .w(px(238.0))
                                    .p(px(10.0))
                                    .rounded(R_6)
                                    .cursor_pointer()
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(if selected { p.accent } else { p.stroke })
                                    .hover(|s| s.border_color(p.stroke_strong))
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.update_appearance(window, cx, |a| {
                                            a.follow_system_theme = false;
                                            a.theme_preset = preset;
                                        });
                                    }))
                                    // Miniature live window preview!
                                    .child(
                                        div()
                                            .h(px(62.0))
                                            .w_full()
                                            .rounded(px(6.0))
                                            .bg(preview.canvas)
                                            .border_1()
                                            .border_color(preview.stroke_strong)
                                            .p(px(5.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            // Mini title bar
                                            .child(
                                                div()
                                                    .h(px(8.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .gap(px(3.0))
                                                            .child(div().w(px(16.0)).h(px(5.0)).rounded(px(3.0)).bg(preview.danger))
                                                            .child(div().w(px(22.0)).h(px(5.0)).rounded(px(3.0)).bg(preview.success)),
                                                    )
                                                    .child(div().w(px(46.0)).h(px(5.0)).rounded(px(2.0)).bg(preview.surface_raised)),
                                            )
                                            // Mini 3-pane cards
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .flex()
                                                    .gap(px(4.0))
                                                    .child(
                                                        div()
                                                            .w(px(38.0))
                                                            .h_full()
                                                            .rounded(px(3.0))
                                                            .bg(preview.surface)
                                                            .border_1()
                                                            .border_color(preview.stroke)
                                                            .p(px(3.0))
                                                            .flex()
                                                            .flex_col()
                                                            .gap(px(3.0))
                                                            .child(div().h(px(6.0)).rounded(px(2.0)).bg(preview.accent.opacity(0.35)))
                                                            .child(div().h(px(4.0)).w(px(24.0)).rounded(px(2.0)).bg(preview.ink_3.opacity(0.5))),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .h_full()
                                                            .rounded(px(3.0))
                                                            .bg(preview.surface)
                                                            .border_1()
                                                            .border_color(preview.stroke)
                                                            .p(px(4.0))
                                                            .flex()
                                                            .flex_col()
                                                            .gap(px(3.0))
                                                            .child(
                                                                div()
                                                                    .h(px(6.0))
                                                                    .rounded(px(2.0))
                                                                    .bg(preview.row_selected)
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(3.0))
                                                                    .child(div().w(px(2.0)).h_full().bg(preview.accent))
                                                                    .child(div().w(px(14.0)).h(px(3.0)).rounded(px(1.0)).bg(preview.info))
                                                                    .child(div().flex_1().h(px(3.0)).rounded(px(1.0)).bg(preview.ink.opacity(0.7))),
                                                            )
                                                            .child(
                                                                div()
                                                                    .h(px(5.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(3.0))
                                                                    .child(div().w(px(14.0)).h(px(3.0)).rounded(px(1.0)).bg(preview.success))
                                                                    .child(div().w(px(44.0)).h(px(3.0)).rounded(px(1.0)).bg(preview.ink_2.opacity(0.6))),
                                                            )
                                                            .child(
                                                                div()
                                                                    .h(px(5.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(3.0))
                                                                    .child(div().w(px(14.0)).h(px(3.0)).rounded(px(1.0)).bg(preview.warning))
                                                                    .child(div().w(px(36.0)).h(px(3.0)).rounded(px(1.0)).bg(preview.ink_2.opacity(0.5))),
                                                            ),
                                                    ),
                                            ),
                                    )
                                    // Theme title + check mark
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(FS_12)
                                                    .font_weight(WEIGHT_SEMIBOLD)
                                                    .text_color(if selected { p.accent } else { p.ink })
                                                    .child(theme_preset_name(lang, preset)),
                                            )
                                            .when(selected, |el| {
                                                el.child(lucide("check").xsmall().text_color(p.accent))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(FS_11)
                                            .text_color(p.ink_3)
                                            .child(theme_preset_desc(lang, preset)),
                                    )
                            })),
                    ),
            ))
            // 3. Accent Color Swatches + Windows System Accent
            .child(settings_card(
                tr(lang, "强调色", "Accent Color"),
                p,
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(choice_pill(
                        "acc-default",
                        tr(lang, "主题默认", "Theme Default"),
                        ap.accent == AccentChoice::PresetDefault,
                        p,
                        cx.listener(|this, _, window, cx| {
                            this.update_appearance(window, cx, |a| a.accent = AccentChoice::PresetDefault);
                        }),
                    ))
                    .child(choice_pill(
                        "acc-win",
                        tr(lang, "跟随 Windows 系统", "Windows System"),
                        ap.accent == AccentChoice::WindowsSystem,
                        p,
                        cx.listener(|this, _, window, cx| {
                            this.update_appearance(window, cx, |a| a.accent = AccentChoice::WindowsSystem);
                        }),
                    ))
                    .children(ACCENT_SWATCHES.iter().enumerate().map(|(ix, &(zh, en, dark_c, light_c))| {
                        let color_val = if p.is_dark { dark_c } else { light_c };
                        let active = matches!(ap.accent, AccentChoice::Custom(c) if c == dark_c || c == light_c);
                        div()
                            .id(("acc-swatch", ix))
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .bg(if active { p.row_selected } else { p.control })
                            .border_1()
                            .border_color(if active { rgb(color_val).into() } else { p.stroke })
                            .hover(|s| s.bg(p.control_hover))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(FS_11)
                            .text_color(if active { p.ink } else { p.ink_2 })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.update_appearance(window, cx, |a| {
                                    a.accent = AccentChoice::Custom(dark_c);
                                });
                            }))
                            .child(div().size(px(11.0)).rounded_full().bg(rgb(color_val)))
                            .child(tr(lang, zh, en))
                    })),
            ))
            // 4. Density, Corner Radius, Typography & Table Polish
            .child(settings_card(
                tr(lang, "布局密度、圆角与字号", "Density, Corners & Typography"),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    // Row density + corner style
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().text_size(FS_12).text_color(p.ink_2).child(tr(lang, "列表密度:", "Density:")))
                                    .child(choice_pill(
                                        "den-compact",
                                        tr(lang, "紧凑", "Compact"),
                                        ap.density == RowDensity::Compact,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_appearance(window, cx, |a| a.density = RowDensity::Compact);
                                        }),
                                    ))
                                    .child(choice_pill(
                                        "den-std",
                                        tr(lang, "标准", "Standard"),
                                        ap.density == RowDensity::Standard,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_appearance(window, cx, |a| a.density = RowDensity::Standard);
                                        }),
                                    ))
                                    .child(choice_pill(
                                        "den-comf",
                                        tr(lang, "舒展", "Comfortable"),
                                        ap.density == RowDensity::Comfortable,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_appearance(window, cx, |a| a.density = RowDensity::Comfortable);
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().text_size(FS_12).text_color(p.ink_2).child(tr(lang, "卡片圆角:", "Corners:")))
                                    .child(choice_pill(
                                        "cor-round",
                                        tr(lang, "圆润", "Rounded"),
                                        ap.corner_style == CornerStyle::Rounded,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_appearance(window, cx, |a| a.corner_style = CornerStyle::Rounded);
                                        }),
                                    ))
                                    .child(choice_pill(
                                        "cor-subtle",
                                        tr(lang, "微圆", "Subtle"),
                                        ap.corner_style == CornerStyle::Subtle,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_appearance(window, cx, |a| a.corner_style = CornerStyle::Subtle);
                                        }),
                                    ))
                                    .child(choice_pill(
                                        "cor-sharp",
                                        tr(lang, "直角", "Sharp"),
                                        ap.corner_style == CornerStyle::Sharp,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_appearance(window, cx, |a| a.corner_style = CornerStyle::Sharp);
                                        }),
                                    )),
                            ),
                    )
                    // Font sizes + toggles
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().text_size(FS_12).text_color(p.ink_2).child(tr(lang, "界面字号:", "UI Font:")))
                                    .children([12u8, 13, 14, 15].into_iter().map(|sz| {
                                        choice_pill(
                                            match sz {
                                                12 => "uifs-12",
                                                13 => "uifs-13",
                                                14 => "uifs-14",
                                                _ => "uifs-15",
                                            },
                                            match sz {
                                                12 => "12px",
                                                13 => "13px",
                                                14 => "14px",
                                                _ => "15px",
                                            },
                                            ap.ui_font_size == sz,
                                            p,
                                            cx.listener(move |this, _, window, cx| {
                                                this.update_appearance(window, cx, |a| a.ui_font_size = sz);
                                            }),
                                        )
                                    }))
                                    .child(div().ml(px(8.0)).text_size(FS_12).text_color(p.ink_2).child(tr(lang, "代码字号:", "Mono:")))
                                    .children([11u8, 12, 13, 14].into_iter().map(|sz| {
                                        choice_pill(
                                            match sz {
                                                11 => "mfs-11",
                                                12 => "mfs-12",
                                                13 => "mfs-13",
                                                _ => "mfs-14",
                                            },
                                            match sz {
                                                11 => "11px",
                                                12 => "12px",
                                                13 => "13px",
                                                _ => "14px",
                                            },
                                            ap.mono_font_size == sz,
                                            p,
                                            cx.listener(move |this, _, window, cx| {
                                                this.update_appearance(window, cx, |a| a.mono_font_size = sz);
                                            }),
                                        )
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(toggle_chip(
                                        "ap-zebra",
                                        tr(lang, "斑马纹", "Zebra Rows"),
                                        ap.show_zebra,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_appearance(window, cx, |a| a.show_zebra = !a.show_zebra);
                                        }),
                                    ))
                                    .child(toggle_chip(
                                        "ap-latbar",
                                        tr(lang, "行内耗时条", "Latency Bar"),
                                        ap.show_latency_bar,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.update_appearance(window, cx, |a| {
                                                a.show_latency_bar = !a.show_latency_bar;
                                            });
                                        }),
                                    )),
                            ),
                    ),
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .id("ap-reset-default")
                            .h(px(28.0))
                            .px(px(12.0))
                            .rounded(p.control_radius)
                            .cursor_pointer()
                            .bg(p.control)
                            .border_1()
                            .border_color(p.stroke)
                            .hover(|s| s.bg(p.control_hover))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(FS_11)
                            .text_color(p.ink_2)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let cur_lang = this.appearance.language;
                                this.update_appearance(window, cx, |a| {
                                    *a = tapline_core::AppearanceConfig {
                                        language: cur_lang,
                                        ..Default::default()
                                    };
                                });
                                this.show_toast(
                                    tr(cur_lang, "已恢复默认外观设置", "Restored default appearance"),
                                    false,
                                    cx,
                                );
                            }))
                            .child(lucide("rotate-ccw").xsmall())
                            .child(tr(lang, "恢复默认外观", "Reset Appearance")),
                    ),
            )
    }

    // ------------------------------------------------------------------
    // 1. Rules Right-Pane Content (embedded inside Full-Window Rules Page)
    // ------------------------------------------------------------------
    fn render_rules_drawer(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let rules = self.backend.proxy_state.config.read().rules.clone();
        let tab = self.rule_tab;

        let supports_method_exclude = matches!(
            tab,
            RuleTab::MapLocal
                | RuleTab::MapRemote
                | RuleTab::Rewrite
                | RuleTab::Breakpoints
                | RuleTab::Block
        );

        let (scenario_desc, pattern_label, target_label, extra_label) = match tab {
            RuleTab::MapLocal => (
                tr(
                    lang,
                    "拦截指定接口并直接返回本地文件内容（JSON/HTML 等），后端未就绪或复现特定数据时直接 Mock。",
                    "Serve a local file when a request matches — ideal for mocking API responses.",
                ),
                tr(lang, "匹配接口 URL（支持 * 通配符，逗号可填多个）", "Match URL Pattern (* wildcard, comma-separated)"),
                tr(lang, "本地 Mock 文件路径（留空则自动新建 JSON 文件）", "Local File Path (leave empty to auto-create JSON)"),
                tr(lang, "返回状态码（默认 200）", "HTTP Status (default 200)"),
            ),
            RuleTab::MapRemote => (
                tr(
                    lang,
                    "把线上或测试环境接口无缝转发到你本机服务（如 http://127.0.0.1:8080），前后端联调神器。",
                    "Forward production/staging API requests to your local server seamlessly.",
                ),
                tr(lang, "匹配线上 URL（如 https://api.prod.com/v1/*）", "Match Remote URL (e.g. https://api.prod.com/v1/*)"),
                tr(lang, "转发目标地址（如 http://127.0.0.1:8080）", "Target Server (e.g. http://127.0.0.1:8080)"),
                tr(lang, "目标路径前缀（可选，例如 /dev）", "Target Path Prefix (optional)"),
            ),
            RuleTab::Rewrite => {
                let (tl, el) = match self.rewrite_action_kind {
                    0 => (
                        tr(lang, "Header 名称（如 Access-Control-Allow-Origin）", "Header Name"),
                        tr(lang, "Header 值（如 * 或 Bearer xxx）", "Header Value"),
                    ),
                    1 => (
                        tr(lang, "要移除的 Header 名称（如 Content-Security-Policy）", "Header Name to Remove"),
                        tr(lang, "无需填写", "Not required"),
                    ),
                    2 => (
                        tr(lang, "无需填写", "Not required"),
                        tr(lang, "目标状态码（如 500、401、200）", "Target Status Code (e.g. 500)"),
                    ),
                    3 => (
                        tr(lang, "JSONPath 路径（如 $.data.vip 或 $.code）", "JSONPath (e.g. $.data.vip)"),
                        tr(lang, "替换成的值（如 true、\"pro\"、0）", "New JSON Value (e.g. true, \"pro\")"),
                    ),
                    _ => (
                        tr(lang, "要匹配的正则或原文", "Regex / Text Pattern"),
                        tr(lang, "替换成的新内容", "Replacement Text"),
                    ),
                };
                (
                    tr(
                        lang,
                        "自动修改请求头、响应头、状态码、JSON 字段或正文内容（支持注入跨域头 CORS、Token 或篡改字段）。",
                        "Automatically modify headers, status codes, JSONPath fields, or body content.",
                    ),
                    tr(lang, "匹配接口 URL（如 *api.example.com/*）", "Match URL Pattern"),
                    tl,
                    el,
                )
            }
            RuleTab::Breakpoints => (
                tr(
                    lang,
                    "命中的请求会在主列表上方暂停，让你当场修改状态码/正文后再放行或中止。",
                    "Pause matching traffic in-flight so you can inspect and modify it live.",
                ),
                tr(lang, "匹配接口 URL（如 */api/order*）", "Match URL Pattern (e.g. */api/order*)"),
                "",
                "",
            ),
            RuleTab::Block => (
                tr(
                    lang,
                    "直接拦截命中的请求不发往上游，可用来屏蔽埋点/轮询杂音，或模拟接口 403/500 故障。",
                    "Block matching requests immediately with a synthetic status code & body.",
                ),
                tr(lang, "要屏蔽的 URL（如 *analytics* 或 */report*）", "URL Pattern to Block"),
                tr(lang, "返回状态码（如 204 空响应 / 403 / 500）", "Return Status (204 / 403 / 500)"),
                tr(lang, "返回正文（可选，如 {\"error\":\"blocked\"}）", "Response Body (optional)"),
            ),
            RuleTab::Throttle => (
                tr(
                    lang,
                    "为指定域名或全部流量注入延迟与限速，测试前端 Loading、骨架屏和超时重试逻辑。",
                    "Simulate slow mobile networks (latency & bandwidth cap) per host or globally.",
                ),
                tr(lang, "目标域名（填 * 表示全部域名，或 *api.example.com）", "Host Pattern (* for all)"),
                tr(lang, "额外延迟（毫秒 ms，如 350）", "Added Latency (ms, e.g. 350)"),
                tr(lang, "下行限速（KB/s，如 60；填 0 不限速）", "Downstream Cap (KB/s, 0=unlimited)"),
            ),
            RuleTab::SslBypass => (
                tr(
                    lang,
                    "部分 App 启用了证书校验（SSL Pinning）导致解密失败，把对应域名加入此处即可直接隧道放行。",
                    "Tunnel pinned hosts without TLS interception so apps keep working.",
                ),
                tr(lang, "要透传的域名（如 *.apple.com 或 api.bank.com）", "Host Pattern (e.g. *.apple.com)"),
                "",
                "",
            ),
        };

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            // Scenario Description + 1-click Presets + Clearly Labeled Form
            .child(
                div()
                    .p(px(12.0))
                    .rounded(p.control_radius)
                    .bg(p.surface_raised)
                    .border_1()
                    .border_color(p.stroke)
                    .flex()
                    .flex_col()
                    .gap(px(9.0))
                    // Plain description
                    .child(
                        div()
                            .text_size(FS_12)
                            .text_color(p.ink_2)
                            .child(scenario_desc),
                    )
                    // One-click scenario templates
                    .child(self.render_rule_presets(tab, p, cx))
                    // Row A: Name + Match Pattern
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(labeled_field(
                                tr(lang, "规则名称（可选）", "Rule Name (optional)"),
                                Input::new(&self.rule_name_input).small(),
                                p,
                            ))
                            .child(labeled_field(
                                pattern_label,
                                Input::new(&self.rule_pattern_input).small(),
                                p,
                            )),
                    )
                    // Row B: Method Include/Exclude + Exclude URL (for HTTP rule types!)
                    .when(supports_method_exclude, |el| {
                        el.child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(FS_11)
                                                        .text_color(p.ink_3)
                                                        .child(tr(
                                                            lang,
                                                            "请求方法（支持排除，如 !OPTIONS）",
                                                            "Method (supports !OPTIONS)",
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .gap(px(3.0))
                                                        .children(
                                                            [
                                                                (tr(lang, "全部", "All"), ""),
                                                                (tr(lang, "排除OPTIONS", "!OPTIONS"), "!OPTIONS"),
                                                                ("GET", "GET"),
                                                                ("POST", "POST"),
                                                                ("POST,PUT", "POST,PUT"),
                                                            ]
                                                            .into_iter()
                                                            .enumerate()
                                                            .map(|(ix, (lbl, val))| {
                                                                div()
                                                                    .id(("rm-chip", ix))
                                                                    .px(px(5.0))
                                                                    .py(px(1.0))
                                                                    .rounded(px(3.0))
                                                                    .cursor_pointer()
                                                                    .bg(p.control)
                                                                    .border_1()
                                                                    .border_color(p.stroke)
                                                                    .hover(|s| s.bg(p.control_hover))
                                                                    .text_size(px(10.0))
                                                                    .text_color(p.ink_2)
                                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                                        this.rule_method_input.update(cx, |s, cx| {
                                                                            s.set_value(val.to_string(), window, cx)
                                                                        });
                                                                    }))
                                                                    .child(lbl)
                                                            }),
                                                        ),
                                                ),
                                        )
                                        .child(Input::new(&self.rule_method_input).small()),
                                )
                                .child(labeled_field(
                                    tr(lang, "排除路径/后缀（可选，逗号分隔）", "Exclude Patterns (optional, comma-separated)"),
                                    Input::new(&self.rule_exclude_input).small(),
                                    p,
                                )),
                        )
                    })
                    // Rewrite options selector
                    .when(tab == RuleTab::Rewrite, |el| {
                        let kinds = [
                            tr(lang, "设置 Header", "Set Header"),
                            tr(lang, "删除 Header", "Remove Header"),
                            tr(lang, "修改状态码", "Set Status"),
                            tr(lang, "改 JSON 字段", "JSONPath"),
                            tr(lang, "正则替换正文", "Regex Body"),
                        ];
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("rw-side-toggle")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(R_4)
                                        .cursor_pointer()
                                        .bg(p.control)
                                        .border_1()
                                        .border_color(p.stroke_strong)
                                        .text_size(FS_11)
                                        .text_color(p.ink)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.rewrite_target = match this.rewrite_target {
                                                RewriteTarget::Request => RewriteTarget::Response,
                                                RewriteTarget::Response => RewriteTarget::Request,
                                            };
                                            cx.notify();
                                        }))
                                        .child(match self.rewrite_target {
                                            RewriteTarget::Request => tr(lang, "作用阶段：请求 (Request)", "Stage: Request"),
                                            RewriteTarget::Response => tr(lang, "作用阶段：响应 (Response)", "Stage: Response"),
                                        }),
                                )
                                .children(kinds.into_iter().enumerate().map(|(ix, k)| {
                                    let active = self.rewrite_action_kind == ix;
                                    div()
                                        .id(("rw-kind", ix))
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded(R_4)
                                        .cursor_pointer()
                                        .bg(if active { p.row_selected } else { p.control })
                                        .border_1()
                                        .border_color(if active { p.accent.opacity(0.45) } else { p.stroke })
                                        .text_size(FS_11)
                                        .text_color(if active { p.accent } else { p.ink_2 })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.rewrite_action_kind = ix;
                                            cx.notify();
                                        }))
                                        .child(k)
                                })),
                        )
                    })
                    // Breakpoint phase selector
                    .when(tab == RuleTab::Breakpoints, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(FS_11)
                                        .text_color(p.ink_3)
                                        .child(tr(lang, "暂停时机:", "Pause on:")),
                                )
                                .children(
                                    [
                                        (BreakpointPhase::Request, tr(lang, "请求发出前", "Request")),
                                        (BreakpointPhase::Response, tr(lang, "响应返回前", "Response")),
                                        (BreakpointPhase::Both, tr(lang, "请求与响应双向", "Both")),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(ix, (ph, lbl))| {
                                        let active = self.rule_bp_phase == ph;
                                        div()
                                            .id(("bp-phase", ix))
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(R_4)
                                            .cursor_pointer()
                                            .bg(if active { p.row_selected } else { p.control })
                                            .border_1()
                                            .border_color(if active { p.accent.opacity(0.45) } else { p.stroke })
                                            .text_size(FS_11)
                                            .text_color(if active { p.accent } else { p.ink_2 })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.rule_bp_phase = ph;
                                                cx.notify();
                                            }))
                                            .child(lbl)
                                    }),
                                ),
                        )
                    })
                    // Row C: Target + Extra (with dynamic labels!)
                    .when(
                        tab != RuleTab::SslBypass && tab != RuleTab::Breakpoints,
                        |el| {
                            el.child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(labeled_field(
                                        target_label,
                                        Input::new(&self.rule_target_input).small(),
                                        p,
                                    ))
                                    .child(labeled_field(
                                        extra_label,
                                        Input::new(&self.rule_extra_input).small(),
                                        p,
                                    )),
                            )
                        },
                    )
                    // Submit row
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.ink_3)
                                    .child(tr(
                                        lang,
                                        "提示：在右侧请求详情顶栏也可以直接点击「Mock 返回 / 转发到本地 / 改写 / 断点 / 屏蔽」一键带入当前接口。",
                                        "Tip: You can also create rules in 1 click directly from any selected request in the Inspector.",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("btn-clear-rule-form")
                                            .h(px(28.0))
                                            .px(px(10.0))
                                            .rounded(p.control_radius)
                                            .cursor_pointer()
                                            .bg(p.control)
                                            .border_1()
                                            .border_color(p.stroke)
                                            .hover(|s| s.bg(p.control_hover))
                                            .text_size(FS_11)
                                            .text_color(p.ink_2)
                                            .flex()
                                            .items_center()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.rule_name_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                                this.rule_pattern_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                                this.rule_method_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                                this.rule_exclude_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                                this.rule_target_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                                this.rule_extra_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                                cx.notify();
                                            }))
                                            .child(tr(lang, "清空表单", "Clear")),
                                    )
                                    .child(
                                        div()
                                            .id("btn-add-rule")
                                            .h(px(28.0))
                                            .px(px(14.0))
                                            .rounded(p.control_radius)
                                            .cursor_pointer()
                                            .flex_shrink_0()
                                            .bg(p.accent)
                                            .text_color(p.on_accent)
                                            .text_size(FS_12)
                                            .font_weight(WEIGHT_SEMIBOLD)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.commit_new_rule(window, cx);
                                            }))
                                            .child(lucide("plus").xsmall())
                                            .child(tr(lang, "添加规则", "Add Rule")),
                                    ),
                            ),
                    ),
            )
            .child(self.render_rules_list(&rules, p, cx))
    }

    fn render_rule_presets(&self, tab: RuleTab, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        type PresetSpec = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str, Option<(RewriteTarget, usize)>);
        let presets: Vec<PresetSpec> = match tab {
            RuleTab::MapLocal => vec![
                (tr(lang, "Mock 200 JSON", "Mock 200 JSON"), "Mock 接口返回", "*/api/example*", "!OPTIONS", "", "", "200", None),
                (tr(lang, "模拟 500 报错", "Mock 500 Error"), "模拟接口异常", "*/api/example*", "!OPTIONS", "", "", "500", None),
            ],
            RuleTab::MapRemote => vec![
                (tr(lang, "线上转本地 :8080", "Prod -> :8080"), "线上转本地 8080", "https://api.example.com/*", "!OPTIONS", "*/health*", "http://127.0.0.1:8080", "", None),
                (tr(lang, "线上转本地 :3000", "Prod -> :3000"), "线上转本地 3000", "https://api.example.com/*", "!OPTIONS", "*/health*", "http://127.0.0.1:3000", "", None),
                (tr(lang, "线上转前端 :5173", "Prod -> :5173"), "线上转 Vite 5173", "https://web.example.com/*", "", "", "http://127.0.0.1:5173", "", None),
            ],
            RuleTab::Rewrite => vec![
                (tr(lang, "注入 CORS 跨域头", "Inject CORS"), "允许跨域 CORS", "*api.example.com/*", "", "", "Access-Control-Allow-Origin", "*", Some((RewriteTarget::Response, 0))),
                (tr(lang, "注入 Auth Token", "Inject Token"), "注入测试 Token", "*api.example.com/*", "!OPTIONS", "", "Authorization", "Bearer YOUR_TOKEN", Some((RewriteTarget::Request, 0))),
                (tr(lang, "篡改 JSON 字段", "Mutate JSON"), "开启 VIP 字段", "*api.example.com/*", "!OPTIONS", "", "$.data.vip", "true", Some((RewriteTarget::Response, 3))),
                (tr(lang, "强制返回 500", "Force 500"), "模拟服务 500", "*api.example.com/*", "!OPTIONS", "", "", "500", Some((RewriteTarget::Response, 2))),
            ],
            RuleTab::Breakpoints => vec![
                (tr(lang, "拦截 POST 提交", "Pause POST"), "断点调试 POST", "*api.example.com/*", "POST,PUT", "", "", "", None),
                (tr(lang, "排除 OPTIONS 全拦截", "Pause Non-OPTIONS"), "断点调试接口", "*api.example.com/*", "!OPTIONS", "*.png,*.css,*.js", "", "", None),
            ],
            RuleTab::Block => vec![
                (tr(lang, "屏蔽埋点上报 (204)", "Block Analytics 204"), "屏蔽埋点上报", "*analytics*,*telemetry*,*collect*", "", "", "204", "", None),
                (tr(lang, "模拟接口 403", "Simulate 403"), "模拟无权限 403", "*/api/target*", "!OPTIONS", "", "403", "{\"code\":403,\"msg\":\"blocked by Tapline\"}", None),
                (tr(lang, "模拟接口 500", "Simulate 500"), "模拟服务异常 500", "*/api/target*", "!OPTIONS", "", "500", "{\"code\":500,\"msg\":\"mock server error\"}", None),
            ],
            RuleTab::Throttle => vec![
                (tr(lang, "4G (50ms / 2MB/s)", "4G"), "4G 移动网络", "*", "", "", "50", "2048", None),
                (tr(lang, "3G 弱网 (350ms / 60KB/s)", "Slow 3G"), "3G 弱网模拟", "*", "", "", "350", "60", None),
                (tr(lang, "极差弱网 (1200ms / 15KB/s)", "Edge 2G"), "极差弱网模拟", "*", "", "", "1200", "15", None),
                (tr(lang, "高延迟 2s (测超时)", "High Latency 2s"), "2秒高延迟测试", "*", "", "", "2000", "0", None),
            ],
            RuleTab::SslBypass => vec![
                (tr(lang, "跳过 Apple 服务", "Bypass Apple"), "Apple 证书固定", "*.apple.com", "", "", "", "", None),
                (tr(lang, "跳过微信域名", "Bypass WeChat"), "微信证书固定", "*.weixin.qq.com", "", "", "", "", None),
            ],
        };

        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(5.0))
            .child(
                div()
                    .text_size(FS_11)
                    .text_color(p.ink_3)
                    .child(tr(lang, "常见场景一键填入:", "Quick templates:")),
            )
            .children(presets.into_iter().enumerate().map(
                |(ix, (label, name, pat, method, exc, target, extra, rw_opt))| {
                    div()
                        .id(("rule-preset", ix))
                        .px(px(8.0))
                        .py(px(2.5))
                        .rounded(px(999.0))
                        .cursor_pointer()
                        .bg(p.control)
                        .border_1()
                        .border_color(p.stroke_strong)
                        .hover(|s| s.bg(p.control_hover))
                        .text_size(px(10.5))
                        .text_color(p.accent)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.rule_name_input
                                .update(cx, |s, cx| s.set_value(name.to_string(), window, cx));
                            this.rule_pattern_input
                                .update(cx, |s, cx| s.set_value(pat.to_string(), window, cx));
                            this.rule_method_input
                                .update(cx, |s, cx| s.set_value(method.to_string(), window, cx));
                            this.rule_exclude_input
                                .update(cx, |s, cx| s.set_value(exc.to_string(), window, cx));
                            this.rule_target_input
                                .update(cx, |s, cx| s.set_value(target.to_string(), window, cx));
                            this.rule_extra_input
                                .update(cx, |s, cx| s.set_value(extra.to_string(), window, cx));
                            if let Some((rt, kind)) = rw_opt {
                                this.rewrite_target = rt;
                                this.rewrite_action_kind = kind;
                            }
                            cx.notify();
                        }))
                        .child(label)
                },
            ))
    }

    fn commit_new_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang();
        let name = self.rule_name_input.read(cx).value().trim().to_string();
        let pat = self.rule_pattern_input.read(cx).value().trim().to_string();
        let method_raw = self.rule_method_input.read(cx).value().trim().to_string();
        let method = if method_raw.is_empty() {
            None
        } else {
            Some(method_raw)
        };
        let exclude_pattern = self.rule_exclude_input.read(cx).value().trim().to_string();
        let target = self.rule_target_input.read(cx).value().trim().to_string();
        let extra = self.rule_extra_input.read(cx).value().trim().to_string();
        if pat.is_empty() {
            self.show_toast(
                tr(lang, "请先填写匹配 URL 或域名（可点上方场景模板一键填入）", "Pattern / Host is required"),
                true,
                cx,
            );
            return;
        }
        let rule_name = if name.is_empty() { pat.clone() } else { name };
        let id = format!("rule-{}", chrono::Utc::now().timestamp_millis());

        {
            let mut cfg = self.backend.proxy_state.config.write();
            match self.rule_tab {
                RuleTab::SslBypass => cfg.rules.ssl_bypass.push(SslBypassRule {
                    id,
                    enabled: true,
                    host_pattern: pat,
                    note: rule_name,
                }),
                RuleTab::MapLocal => {
                    let status = extra.parse::<u16>().unwrap_or(200);
                    let local_path = if target.is_empty() {
                        let mocks_dir = tapline_core::AppConfig::data_dir().join("mocks");
                        let _ = std::fs::create_dir_all(&mocks_dir);
                        let p = mocks_dir.join(format!("mock-{}.json", chrono::Utc::now().timestamp()));
                        let sample = if status >= 400 {
                            format!("{{\n  \"code\": {status},\n  \"msg\": \"mock error\"\n}}\n")
                        } else {
                            "{\n  \"code\": 0,\n  \"msg\": \"ok\",\n  \"data\": {}\n}\n".to_string()
                        };
                        let _ = std::fs::write(&p, sample);
                        p
                    } else {
                        target.into()
                    };
                    cfg.rules.map_local.push(MapLocalRule {
                        id,
                        name: rule_name,
                        enabled: true,
                        url_pattern: pat,
                        exclude_pattern,
                        method,
                        local_path,
                        status_code: status,
                        content_type: Some("application/json; charset=utf-8".into()),
                        extra_headers: vec![],
                    });
                }
                RuleTab::MapRemote => {
                    let eff_target = if target.is_empty() {
                        "http://127.0.0.1:8080".to_string()
                    } else {
                        target
                    };
                    let (scheme, rest) = if let Some(r) = eff_target.strip_prefix("https://") {
                        ("https", r)
                    } else if let Some(r) = eff_target.strip_prefix("http://") {
                        ("http", r)
                    } else {
                        ("http", eff_target.as_str())
                    };
                    let (host, port) = match rest.trim_end_matches('/').rsplit_once(':') {
                        Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(80)),
                        None => (
                            rest.trim_end_matches('/').to_string(),
                            if scheme == "https" { 443 } else { 80 },
                        ),
                    };
                    cfg.rules.map_remote.push(MapRemoteRule {
                        id,
                        name: rule_name,
                        enabled: true,
                        url_pattern: pat,
                        exclude_pattern,
                        method,
                        target_scheme: scheme.into(),
                        target_host: host,
                        target_port: port,
                        target_path_prefix: if extra.is_empty() { None } else { Some(extra) },
                        preserve_host_header: false,
                    });
                }
                RuleTab::Rewrite => {
                    let action = match self.rewrite_action_kind {
                        0 => RewriteAction::SetHeader {
                            name: target,
                            value: extra,
                        },
                        1 => RewriteAction::RemoveHeader { name: target },
                        2 => RewriteAction::SetStatus {
                            status: extra.parse().unwrap_or(500),
                        },
                        3 => RewriteAction::SetJsonPath {
                            path: target,
                            json_value: extra,
                        },
                        _ => RewriteAction::ReplaceBodyRegex {
                            pattern: target,
                            replacement: extra,
                        },
                    };
                    cfg.rules.rewrites.push(RewriteRule {
                        id,
                        name: rule_name,
                        enabled: true,
                        url_pattern: pat,
                        exclude_pattern,
                        method,
                        target: self.rewrite_target,
                        action,
                    });
                }
                RuleTab::Breakpoints => cfg.rules.breakpoints.push(BreakpointRule {
                    id,
                    name: rule_name,
                    enabled: true,
                    url_pattern: pat,
                    exclude_pattern,
                    method,
                    phase: self.rule_bp_phase,
                }),
                RuleTab::Block => cfg.rules.blocks.push(BlockRule {
                    id,
                    name: rule_name,
                    enabled: true,
                    url_pattern: pat,
                    exclude_pattern,
                    method,
                    status_code: target.parse().unwrap_or(403),
                    body: extra,
                }),
                RuleTab::Throttle => cfg.rules.throttles.push(ThrottleRule {
                    id,
                    name: rule_name,
                    enabled: true,
                    host_pattern: pat,
                    latency_ms: target.parse().unwrap_or(350),
                    downstream_kbps: extra.parse().unwrap_or(60),
                    upstream_kbps: 0,
                }),
            }
            let _ = cfg.save();
        }
        self.rule_name_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.rule_pattern_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.rule_method_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.rule_exclude_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.rule_target_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.rule_extra_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.show_toast(tr(lang, "规则已保存并生效", "Rule saved & active"), false, cx);
    }

    fn format_method_exclude_meta(method: Option<&str>, exclude: &str) -> String {
        let mut parts = Vec::new();
        if let Some(m) = method
            && !m.trim().is_empty()
        {
            parts.push(format!("方法: {}", m.trim()));
        }
        if !exclude.trim().is_empty() {
            parts.push(format!("排除: {}", exclude.trim()));
        }
        parts.join("  ·  ")
    }

    fn render_rules_list(
        &self,
        rules: &tapline_core::RuleSet,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        // (id, enabled, primary, sub, optional_file_to_edit)
        let rows: Vec<(String, bool, String, String, Option<std::path::PathBuf>)> = match self.rule_tab {
            RuleTab::SslBypass => rules
                .ssl_bypass
                .iter()
                .map(|r| (r.id.clone(), r.enabled, r.host_pattern.clone(), r.note.clone(), None))
                .collect(),
            RuleTab::MapLocal => rules
                .map_local
                .iter()
                .map(|r| {
                    let meta = Self::format_method_exclude_meta(r.method.as_deref(), &r.exclude_pattern);
                    let detail = if meta.is_empty() {
                        format!("{}  →  {} (HTTP {})", r.url_pattern, r.local_path.display(), r.status_code)
                    } else {
                        format!("{}  ({meta})  →  {} (HTTP {})", r.url_pattern, r.local_path.display(), r.status_code)
                    };
                    (r.id.clone(), r.enabled, r.name.clone(), detail, Some(r.local_path.clone()))
                })
                .collect(),
            RuleTab::MapRemote => rules
                .map_remote
                .iter()
                .map(|r| {
                    let meta = Self::format_method_exclude_meta(r.method.as_deref(), &r.exclude_pattern);
                    let detail = if meta.is_empty() {
                        format!("{}  →  {}://{}:{}", r.url_pattern, r.target_scheme, r.target_host, r.target_port)
                    } else {
                        format!("{}  ({meta})  →  {}://{}:{}", r.url_pattern, r.target_scheme, r.target_host, r.target_port)
                    };
                    (r.id.clone(), r.enabled, r.name.clone(), detail, None)
                })
                .collect(),
            RuleTab::Rewrite => rules
                .rewrites
                .iter()
                .map(|r| {
                    let stage = match r.target {
                        RewriteTarget::Request => tr(lang, "请求", "Req"),
                        RewriteTarget::Response => tr(lang, "响应", "Resp"),
                    };
                    let act = match &r.action {
                        RewriteAction::SetHeader { name, value } => format!("设置 Header: {name} = {value}"),
                        RewriteAction::RemoveHeader { name } => format!("移除 Header: {name}"),
                        RewriteAction::SetQueryParam { name, value } => format!("设置参数: {name}={value}"),
                        RewriteAction::SetStatus { status } => format!("修改状态码为 HTTP {status}"),
                        RewriteAction::SetJsonPath { path, json_value } => format!("改 JSON {path} = {json_value}"),
                        RewriteAction::ReplaceBodyRegex { pattern, replacement } => format!("正则替换 /{pattern}/ → {replacement}"),
                    };
                    let meta = Self::format_method_exclude_meta(r.method.as_deref(), &r.exclude_pattern);
                    let sub = if meta.is_empty() {
                        format!("[{stage}] {}  ·  {act}", r.url_pattern)
                    } else {
                        format!("[{stage}] {}  ({meta})  ·  {act}", r.url_pattern)
                    };
                    (r.id.clone(), r.enabled, r.name.clone(), sub, None)
                })
                .collect(),
            RuleTab::Breakpoints => rules
                .breakpoints
                .iter()
                .map(|r| {
                    let phase_lbl = match r.phase {
                        BreakpointPhase::Request => tr(lang, "请求前暂停", "Request"),
                        BreakpointPhase::Response => tr(lang, "响应前暂停", "Response"),
                        BreakpointPhase::Both => tr(lang, "双向暂停", "Both"),
                    };
                    let meta = Self::format_method_exclude_meta(r.method.as_deref(), &r.exclude_pattern);
                    let sub = if meta.is_empty() {
                        format!("[{phase_lbl}] {}", r.url_pattern)
                    } else {
                        format!("[{phase_lbl}] {}  ({meta})", r.url_pattern)
                    };
                    (r.id.clone(), r.enabled, r.name.clone(), sub, None)
                })
                .collect(),
            RuleTab::Block => rules
                .blocks
                .iter()
                .map(|r| {
                    let meta = Self::format_method_exclude_meta(r.method.as_deref(), &r.exclude_pattern);
                    let sub = if meta.is_empty() {
                        format!("{}  →  拦截返回 HTTP {}", r.url_pattern, r.status_code)
                    } else {
                        format!("{}  ({meta})  →  拦截返回 HTTP {}", r.url_pattern, r.status_code)
                    };
                    (r.id.clone(), r.enabled, r.name.clone(), sub, None)
                })
                .collect(),
            RuleTab::Throttle => rules
                .throttles
                .iter()
                .map(|r| {
                    let bw = if r.downstream_kbps == 0 {
                        tr(lang, "不限速", "unlimited").to_string()
                    } else {
                        format!("{} KB/s", r.downstream_kbps)
                    };
                    (
                        r.id.clone(),
                        r.enabled,
                        r.name.clone(),
                        format!("域名: {}  ·  延迟 +{}ms  ·  限速 {bw}", r.host_pattern, r.latency_ms),
                        None,
                    )
                })
                .collect(),
        };

        let tab = self.rule_tab;
        div()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .when(rows.is_empty(), |el| {
                el.child(
                    div()
                        .py(px(16.0))
                        .text_center()
                        .text_size(FS_12)
                        .text_color(p.ink_3)
                        .child(tr(
                            lang,
                            "当前分类暂无规则，可点击上方「常见场景一键填入」快速创建。",
                            "No rules in this category yet. Click a quick template above to start.",
                        )),
                )
            })
            .children(rows.into_iter().enumerate().map(|(ix, (id, enabled, primary, sub, edit_path))| {
                let id_toggle = id.clone();
                let id_del = id.clone();
                div()
                    .id(("rule-item", ix))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(p.control_radius)
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.stroke)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(FS_12)
                                    .font_weight(WEIGHT_MEDIUM)
                                    .text_color(if enabled { p.ink } else { p.ink_3 })
                                    .child(primary),
                            )
                            .child(
                                div()
                                    .mono_text()
                                    .text_size(FS_11)
                                    .text_color(p.ink_2)
                                    .child(sub),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when_some(edit_path, |el, path| {
                                el.child(
                                    div()
                                        .id(("rule-edit-file", ix))
                                        .px(px(7.0))
                                        .py(px(3.0))
                                        .rounded(R_4)
                                        .cursor_pointer()
                                        .bg(p.control)
                                        .border_1()
                                        .border_color(p.stroke)
                                        .hover(|s| s.bg(p.control_hover))
                                        .text_size(FS_11)
                                        .text_color(p.ink_2)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let l = this.lang();
                                            let editor = this.backend.proxy_state.config.read().external_editor.clone();
                                            let cmd = if editor.trim().is_empty() { "notepad".to_string() } else { editor };
                                            let res = std::process::Command::new(&cmd)
                                                .arg(&path)
                                                .spawn()
                                                .or_else(|_| std::process::Command::new("notepad.exe").arg(&path).spawn());
                                            match res {
                                                Ok(_) => this.show_toast(tr(l, "已在编辑器中打开 Mock 文件", "Opened Mock file in editor"), false, cx),
                                                Err(e) => this.show_toast(format!("{e}"), true, cx),
                                            }
                                        }))
                                        .child(tr(lang, "编辑文件", "Edit File")),
                                )
                            })
                            .child(
                                div()
                                    .id(("rule-tog", ix))
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(if enabled { p.success_soft } else { p.control })
                                    .text_size(FS_11)
                                    .text_color(if enabled { p.success } else { p.ink_3 })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.mutate_rule_toggle(tab, &id_toggle);
                                        cx.notify();
                                    }))
                                    .child(if enabled {
                                        tr(lang, "启用", "ON")
                                    } else {
                                        tr(lang, "停用", "OFF")
                                    }),
                            )
                            .child(
                                div()
                                    .id(("rule-del", ix))
                                    .p(px(4.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.danger_soft))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.mutate_rule_delete(tab, &id_del);
                                        cx.notify();
                                    }))
                                    .child(lucide("trash").xsmall().text_color(p.danger)),
                            ),
                    )
            }))
    }

    fn mutate_rule_toggle(&mut self, tab: RuleTab, id: &str) {
        let mut cfg = self.backend.proxy_state.config.write();
        match tab {
            RuleTab::SslBypass => {
                if let Some(r) = cfg.rules.ssl_bypass.iter_mut().find(|r| r.id == id) {
                    r.enabled = !r.enabled;
                }
            }
            RuleTab::MapLocal => {
                if let Some(r) = cfg.rules.map_local.iter_mut().find(|r| r.id == id) {
                    r.enabled = !r.enabled;
                }
            }
            RuleTab::MapRemote => {
                if let Some(r) = cfg.rules.map_remote.iter_mut().find(|r| r.id == id) {
                    r.enabled = !r.enabled;
                }
            }
            RuleTab::Rewrite => {
                if let Some(r) = cfg.rules.rewrites.iter_mut().find(|r| r.id == id) {
                    r.enabled = !r.enabled;
                }
            }
            RuleTab::Breakpoints => {
                if let Some(r) = cfg.rules.breakpoints.iter_mut().find(|r| r.id == id) {
                    r.enabled = !r.enabled;
                }
            }
            RuleTab::Block => {
                if let Some(r) = cfg.rules.blocks.iter_mut().find(|r| r.id == id) {
                    r.enabled = !r.enabled;
                }
            }
            RuleTab::Throttle => {
                if let Some(r) = cfg.rules.throttles.iter_mut().find(|r| r.id == id) {
                    r.enabled = !r.enabled;
                }
            }
        }
        let _ = cfg.save();
    }

    fn mutate_rule_delete(&mut self, tab: RuleTab, id: &str) {
        let mut cfg = self.backend.proxy_state.config.write();
        match tab {
            RuleTab::SslBypass => cfg.rules.ssl_bypass.retain(|r| r.id != id),
            RuleTab::MapLocal => cfg.rules.map_local.retain(|r| r.id != id),
            RuleTab::MapRemote => cfg.rules.map_remote.retain(|r| r.id != id),
            RuleTab::Rewrite => cfg.rules.rewrites.retain(|r| r.id != id),
            RuleTab::Breakpoints => cfg.rules.breakpoints.retain(|r| r.id != id),
            RuleTab::Block => cfg.rules.blocks.retain(|r| r.id != id),
            RuleTab::Throttle => cfg.rules.throttles.retain(|r| r.id != id),
        }
        let _ = cfg.save();
    }

    // ------------------------------------------------------------------
    // 2. Edit & Replay Drawer
    // ------------------------------------------------------------------
    fn render_replay_drawer(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let methods = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
        let ext_file = self.external_edit_file.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(div().flex().items_center().gap(px(4.0)).children(
                methods.into_iter().enumerate().map(|(ix, m)| {
                    let active = self.replay_method == m;
                    div()
                        .id(("rmethod", ix))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(R_4)
                        .cursor_pointer()
                        .bg(if active { p.row_selected } else { p.control })
                        .text_size(FS_11)
                        .font_weight(WEIGHT_SEMIBOLD)
                        .text_color(if active { p.accent } else { p.ink_2 })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.replay_method = m.to_string();
                            cx.notify();
                        }))
                        .child(m)
                }),
            ))
            .child(div().mono_text().child(Input::new(&self.replay_url_input).small()))
            .child(
                div()
                    .text_size(FS_11)
                    .font_weight(WEIGHT_SEMIBOLD)
                    .text_color(p.ink_3)
                    .child(tr(lang, "请求头（每行一组 Name: Value）", "HEADERS (Name: Value per line)")),
            )
            .child(
                div()
                    .w_full()
                    .mono_text()
                    .child(Textarea::new(&self.replay_headers_input).small().h(px(210.0))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .text_color(p.ink_3)
                            .child(tr(lang, "请求正文", "BODY")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("replay-open-ext")
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.control)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .text_size(FS_11)
                                    .text_color(p.ink_2)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        let body = this.replay_body_input.read(cx).value().to_string();
                                        match this.backend.open_in_external_editor(&body, "json") {
                                            Ok(path) => {
                                                this.external_edit_file = Some(path.clone());
                                                this.show_toast(
                                                    format!("{} {}", tr(l, "已在外部编辑器打开:", "Opened in external editor:"), path.display()),
                                                    false,
                                                    cx,
                                                );
                                            }
                                            Err(e) => this.show_toast(format!("{e}"), true, cx),
                                        }
                                    }))
                                    .child(tr(lang, "用外部编辑器编辑", "Open in External Editor")),
                            )
                            .when_some(ext_file, |el, path| {
                                el.child(
                                    div()
                                        .id("replay-reload-ext")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(R_4)
                                        .cursor_pointer()
                                        .bg(p.info_soft)
                                        .text_size(FS_11)
                                        .text_color(p.info)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let l = this.lang();
                                            if let Ok(updated) = std::fs::read_to_string(&path) {
                                                this.replay_body_input.update(cx, |s, cx| {
                                                    s.set_value(updated, window, cx)
                                                });
                                                this.show_toast(tr(l, "已回填修改后的正文", "Reloaded edited body"), false, cx);
                                            }
                                        }))
                                        .child(tr(lang, "回填文件", "Reload File")),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .mono_text()
                    .child(Textarea::new(&self.replay_body_input).small().h(px(300.0))),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("btn-reset-replay")
                            .h(px(30.0))
                            .px(px(11.0))
                            .rounded(p.control_radius)
                            .cursor_pointer()
                            .bg(p.control)
                            .border_1()
                            .border_color(p.stroke)
                            .hover(|s| s.bg(p.control_hover))
                            .text_size(FS_11)
                            .text_color(p.ink_2)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let l = this.lang();
                                if let Some(src_id) = this.replay_source_id
                                    && let Some(rec) = this.backend.proxy_state.store.get_record(src_id)
                                {
                                    this.open_edit_replay(&rec, window, cx);
                                    this.show_toast(tr(l, "已还原为原始请求内容", "Reset to original request"), false, cx);
                                }
                            }))
                            .child(lucide("rotate-ccw").xsmall())
                            .child(tr(lang, "还原为原请求", "Reset Original")),
                    )
                    .child(
                        div()
                            .id("btn-send-replay")
                            .h(px(32.0))
                            .px(px(16.0))
                            .rounded(p.control_radius)
                            .cursor_pointer()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(FS_12)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_click(cx.listener(|this, _, _, cx| this.send_replay_from_drawer(cx)))
                            .child(lucide("send").xsmall())
                            .child(tr(lang, "发送请求", "Send Request")),
                    ),
            )
    }

    // ------------------------------------------------------------------
    // 3. Diff Drawer
    // ------------------------------------------------------------------
    fn render_diff_drawer(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let Some((left_id, right_id)) = self.selected_id.zip(self.compare_id) else {
            return div()
                .text_size(FS_12)
                .text_color(p.ink_3)
                .child(tr(
                    lang,
                    "请先点选一条请求，再按住 Ctrl 点击第二条请求即可对比。",
                    "Select one request, then Ctrl+Click a second request to compare.",
                ))
                .into_any_element();
        };
        let Some(left) = self.backend.proxy_state.store.get_record(left_id) else {
            return div().child("Left record unavailable").into_any_element();
        };
        let Some(right) = self.backend.proxy_state.store.get_record(right_id) else {
            return div().child("Right record unavailable").into_any_element();
        };
        let diff = diff_records(&left, &right, &self.backend.proxy_state.store.bodies);

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .text_size(FS_11)
                            .mono_text()
                            .child(div().truncate().text_color(p.danger).child(format!("- {}", diff.left_title)))
                            .child(div().truncate().text_color(p.success).child(format!("+ {}", diff.right_title))),
                    )
                    .child(
                        div()
                            .id("diff-clear-and-close")
                            .h(px(26.0))
                            .px(px(10.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .flex_shrink_0()
                            .bg(p.control)
                            .border_1()
                            .border_color(p.stroke_strong)
                            .hover(|s| s.bg(p.control_hover))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(FS_11)
                            .text_color(p.ink)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_compare(cx);
                            }))
                            .child(lucide("x").xsmall())
                            .child(tr(lang, "取消对比并关闭", "Clear & Close")),
                    ),
            )
            .child(render_diff_section(tr(lang, "请求头差异", "REQUEST HEADERS"), &diff.request_headers, p))
            .child(render_diff_section(tr(lang, "请求正文差异", "REQUEST BODY"), &diff.request_body, p))
            .child(render_diff_section(tr(lang, "响应头差异", "RESPONSE HEADERS"), &diff.response_headers, p))
            .child(render_diff_section(tr(lang, "响应正文差异", "RESPONSE BODY"), &diff.response_body, p))
            .into_any_element()
    }

    // ------------------------------------------------------------------
    // 4. Global Full-Text Search Drawer
    // ------------------------------------------------------------------
    fn render_search_drawer(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().flex_1().child(Input::new(&self.search_input).small()))
                    .child(
                        div()
                            .id("search-regex")
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .bg(if self.search_regex { p.row_selected } else { p.control })
                            .text_size(FS_11)
                            .text_color(if self.search_regex { p.accent } else { p.ink_2 })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.search_regex = !this.search_regex;
                                let q = this.search_input.read(cx).value().to_string();
                                this.run_global_search(&q);
                                cx.notify();
                            }))
                            .child(tr(lang, ".* 正则", ".* Regex")),
                    )
                    .child(
                        div()
                            .id("search-case")
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .bg(if self.search_case { p.row_selected } else { p.control })
                            .text_size(FS_11)
                            .text_color(if self.search_case { p.accent } else { p.ink_2 })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.search_case = !this.search_case;
                                let q = this.search_input.read(cx).value().to_string();
                                this.run_global_search(&q);
                                cx.notify();
                            }))
                            .child("Aa"),
                    )
                    .child(
                        div()
                            .id("search-clear-btn")
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .bg(p.control)
                            .border_1()
                            .border_color(p.stroke)
                            .hover(|s| s.bg(p.control_hover))
                            .text_size(FS_11)
                            .text_color(p.ink_2)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.search_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                this.search_regex = false;
                                this.search_case = false;
                                this.search_results.clear();
                                cx.notify();
                            }))
                            .child(tr(lang, "清空", "Clear")),
                    ),
            )
            .child(
                div()
                    .text_size(FS_11)
                    .text_color(p.ink_3)
                    .child(format!(
                        "{} {}",
                        self.search_results.len(),
                        tr(lang, "条命中结果", "matches across active session")
                    )),
            )
            .children(self.search_results.iter().take(80).enumerate().map(|(ix, m)| {
                let rid = m.record_id;
                div()
                    .id(("sres", ix))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(R_4)
                    .cursor_pointer()
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.stroke)
                    .hover(|s| s.bg(p.row_hover))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .mono_text()
                    .text_size(FS_11)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.page = MainPage::Traffic;
                        this.drawer = ActiveDrawer::None;
                        this.select_record(rid, false, window, cx);
                        cx.notify();
                    }))
                    .child(div().text_color(p.accent).child(format!("#{rid}")))
                    .child(
                        div()
                            .px(px(5.0))
                            .rounded(px(3.0))
                            .bg(p.control)
                            .text_color(p.ink_2)
                            .child(m.location.clone()),
                    )
                    .child(div().flex_1().truncate().text_color(p.ink).child(m.snippet.clone()))
            }))
    }

    // ------------------------------------------------------------------
    // 5. Quick Codec & JWT Drawer
    // ------------------------------------------------------------------
    fn render_codec_drawer(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let input = self.codec_input.read(cx).value().to_string();
        let output = if input.trim().is_empty() {
            String::new()
        } else {
            match self.codec_mode {
                CodecMode::Base64Decode => base64_decode(&input).unwrap_or_else(|e| e.to_string()),
                CodecMode::Base64Encode => base64_encode(&input),
                CodecMode::UrlDecode => url_decode(&input).unwrap_or_else(|e| e.to_string()),
                CodecMode::UrlEncode => url_encode(&input),
                CodecMode::UnicodeUnescape => unicode_unescape(&input),
                CodecMode::Timestamp => decode_timestamp(&input).unwrap_or_else(|e| e.to_string()),
                CodecMode::JwtDecode => match decode_jwt(&input) {
                    Some(j) => format!(
                        "HEADER:\n{}\n\nPAYLOAD:\n{}\n\nEXPIRES: {}",
                        j.header_pretty,
                        j.payload_pretty,
                        j.expires_at.unwrap_or_else(|| "none".into())
                    ),
                    None => tr(lang, "不是有效的三段式 JWT", "Not a valid 3-part JWT").into(),
                },
            }
        };
        let out_copy = output.clone();
        let modes = [
            (CodecMode::Base64Decode, tr(lang, "Base64 解码", "Base64 Dec")),
            (CodecMode::Base64Encode, tr(lang, "Base64 编码", "Base64 Enc")),
            (CodecMode::UrlDecode, tr(lang, "URL 解码", "URL Dec")),
            (CodecMode::UrlEncode, tr(lang, "URL 编码", "URL Enc")),
            (CodecMode::UnicodeUnescape, "\\uXXXX"),
            (CodecMode::Timestamp, tr(lang, "时间戳", "Timestamp")),
            (CodecMode::JwtDecode, "JWT"),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(div().flex().flex_wrap().gap(px(4.0)).children(
                        modes.into_iter().enumerate().map(|(ix, (m, label))| {
                            let active = self.codec_mode == m;
                            div()
                                .id(("cmode", ix))
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(R_4)
                                .cursor_pointer()
                                .bg(if active { p.row_selected } else { p.control })
                                .text_size(FS_11)
                                .text_color(if active { p.accent } else { p.ink_2 })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.codec_mode = m;
                                    cx.notify();
                                }))
                                .child(label)
                        }),
                    ))
                    .child(
                        div()
                            .id("codec-clear-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .bg(p.control)
                            .border_1()
                            .border_color(p.stroke)
                            .hover(|s| s.bg(p.control_hover))
                            .text_size(FS_11)
                            .text_color(p.ink_2)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.codec_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                cx.notify();
                            }))
                            .child(tr(lang, "清空", "Clear")),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .mono_text()
                    .child(Textarea::new(&self.codec_input).small().h(px(180.0))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .text_color(p.ink_3)
                            .child(tr(lang, "转换结果", "OUTPUT")),
                    )
                    .child(
                        div()
                            .id("codec-copy")
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .bg(p.control)
                            .text_size(FS_11)
                            .text_color(p.ink)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let l = this.lang();
                                cx.write_to_clipboard(ClipboardItem::new_string(out_copy.clone()));
                                this.show_toast(tr(l, "已复制结果", "Copied output"), false, cx);
                            }))
                            .child(tr(lang, "复制结果", "Copy Output")),
                    ),
            )
            .child(
                div()
                    .p(px(10.0))
                    .min_h(px(120.0))
                    .rounded(p.control_radius)
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.stroke)
                    .mono_text()
                    .text_size(p.mono_fs)
                    .text_color(p.ink)
                    .child(output),
            )
    }

    // ------------------------------------------------------------------
    // 6. Export Request as Code Drawer
    // ------------------------------------------------------------------
    fn render_code_export_drawer(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let Some(rec) = self.selected_record().cloned() else {
            return div()
                .child(tr(lang, "请先选择一条请求。", "Select a request first."))
                .into_any_element();
        };
        let body_text = self
            .backend
            .proxy_state
            .store
            .bodies
            .load(&rec.request.body)
            .ok()
            .and_then(|b| {
                decode_body(
                    b,
                    rec.request.content_type.as_deref(),
                    rec.request.content_encoding.as_deref(),
                )
                .text
            });

        let snippet = match self.code_lang {
            CodeExportLang::Curl => to_curl(&rec.request, body_text.as_deref()),
            CodeExportLang::Fetch => to_fetch_js(&rec.request, body_text.as_deref()),
            CodeExportLang::Go => to_go_http(&rec.request, body_text.as_deref()),
            CodeExportLang::Python => to_python_requests(&rec.request, body_text.as_deref()),
        };
        let copy_snip = snippet.clone();
        let langs = [
            (CodeExportLang::Curl, "cURL"),
            (CodeExportLang::Fetch, "JavaScript fetch"),
            (CodeExportLang::Go, "Go net/http"),
            (CodeExportLang::Python, "Python requests"),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().flex().gap(px(4.0)).children(
                        langs.into_iter().enumerate().map(|(ix, (l, name))| {
                            let active = self.code_lang == l;
                            div()
                                .id(("clang", ix))
                                .px(px(9.0))
                                .py(px(4.0))
                                .rounded(R_4)
                                .cursor_pointer()
                                .bg(if active { p.row_selected } else { p.control })
                                .text_size(FS_11)
                                .text_color(if active { p.accent } else { p.ink_2 })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.code_lang = l;
                                    cx.notify();
                                }))
                                .child(name)
                        }),
                    ))
                    .child(
                        div()
                            .id("copy-code-snip")
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let l = this.lang();
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_snip.clone()));
                                this.show_toast(tr(l, "已复制代码片段", "Copied code snippet"), false, cx);
                            }))
                            .child(tr(lang, "复制代码", "Copy Code")),
                    ),
            )
            .child(
                div()
                    .p(px(12.0))
                    .rounded(p.control_radius)
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.stroke)
                    .mono_text()
                    .text_size(p.mono_fs)
                    .text_color(p.ink)
                    .child(snippet),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------------
    // 7. Full-Window Native Windows 11 Settings Page (Zero Jumping!)
    // ------------------------------------------------------------------
    pub(crate) fn render_settings_page(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let cfg = self.backend.proxy_state.config.read().clone();
        let cert_ok = *self.backend.cert_installed.lock();
        let mcp_running = self.backend.is_mcp_running();
        let section = self.settings_section;

        let nav_items: [(SettingsSection, &'static str, &'static str, Option<bool>); 5] = [
            (
                SettingsSection::Proxy,
                "globe",
                tr(lang, "代理与网络", "Proxy & Network"),
                None,
            ),
            (
                SettingsSection::Certificate,
                "shield-check",
                tr(lang, "HTTPS 证书", "HTTPS Certificate"),
                Some(cert_ok),
            ),
            (
                SettingsSection::Appearance,
                "palette",
                tr(lang, "外观与语言", "Appearance & Language"),
                None,
            ),
            (
                SettingsSection::Mcp,
                "cpu",
                tr(lang, "AI / MCP 集成", "AI & MCP Server"),
                mcp_running.then_some(true),
            ),
            (
                SettingsSection::General,
                "sliders-horizontal",
                tr(lang, "通用与数据", "General & Data"),
                None,
            ),
        ];

        let heading = match section {
            SettingsSection::Proxy => tr(lang, "代理与网络", "Proxy & Network"),
            SettingsSection::Certificate => tr(lang, "HTTPS 证书", "HTTPS Certificate"),
            SettingsSection::Appearance => tr(lang, "外观与语言", "Appearance & Language"),
            SettingsSection::Mcp => tr(lang, "AI / MCP 集成", "AI & MCP Server"),
            SettingsSection::General => tr(lang, "通用与数据", "General & Data"),
        };

        let right_content: AnyElement = match section {
            SettingsSection::Proxy => self.render_settings_proxy(&cfg, p, cx).into_any_element(),
            SettingsSection::Certificate => self.render_settings_cert(p, cx).into_any_element(),
            SettingsSection::Appearance => self.render_appearance_drawer(p, cx).into_any_element(),
            SettingsSection::Mcp => self.render_settings_mcp(&cfg, p, cx).into_any_element(),
            SettingsSection::General => self.render_settings_general(p, cx).into_any_element(),
        };

        div()
            .size_full()
            .rounded(p.card_radius)
            .bg(p.surface)
            .border_1()
            .border_color(p.stroke)
            .flex()
            .overflow_hidden()
            // Left Fixed Category Navigation Rail (212px)
            .child(
                div()
                    .w(px(212.0))
                    .flex_shrink_0()
                    .h_full()
                    .p(px(12.0))
                    .bg(p.surface_raised)
                    .border_r_1()
                    .border_color(p.stroke)
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .px(px(10.0))
                            .pb(px(6.0))
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .text_color(p.ink_3)
                            .child(tr(lang, "设置", "SETTINGS")),
                    )
                    .children(nav_items.into_iter().enumerate().map(|(ix, (sec, icon, label, dot))| {
                        let active = sec == section;
                        div()
                            .id(("set-nav", ix))
                            .h(px(34.0))
                            .px(px(10.0))
                            .rounded(p.control_radius)
                            .cursor_pointer()
                            .relative()
                            .bg(if active { p.row_selected } else { gpui_kit::transparent_black() })
                            .hover(|s| s.bg(p.row_hover))
                            .flex()
                            .items_center()
                            .justify_between()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings_section = sec;
                                cx.notify();
                            }))
                            .when(active, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .left(px(0.0))
                                        .top(px(7.0))
                                        .bottom(px(7.0))
                                        .w(px(3.0))
                                        .rounded(px(2.0))
                                        .bg(p.accent),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .text_size(FS_12)
                                    .font_weight(if active { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
                                    .text_color(if active { p.ink } else { p.ink_2 })
                                    .child(
                                        lucide(icon)
                                            .xsmall()
                                            .text_color(if active { p.accent } else { p.ink_3 }),
                                    )
                                    .child(label),
                            )
                            .when_some(dot, |el, ok| {
                                el.child(
                                    div()
                                        .size(px(6.0))
                                        .rounded_full()
                                        .bg(if ok { p.success } else { p.warning }),
                                )
                            })
                    })),
            )
            // Right Focused Scrollable Content Pane (Comfortable Reading Width)
            .child(
                div()
                    .id("settings-right-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px(px(28.0))
                    .py(px(22.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(820.0))
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(heading),
                            )
                            .child(right_content),
                    ),
            )
    }

    fn render_settings_proxy(
        &self,
        cfg: &tapline_core::AppConfig,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(settings_card(
                tr(lang, "代理监听、HTTP/3 降级与本机回环", "Proxy Listener, QUIC Downgrade & Loopback"),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(div().text_size(FS_12).text_color(p.ink_2).child(tr(lang, "监听端口:", "Port:")))
                            .child(div().w(px(90.0)).child(Input::new(&self.settings_port_input).small()))
                            .child(
                                div()
                                    .id("btn-apply-port")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.control)
                                    .border_1()
                                    .border_color(p.stroke_strong)
                                    .text_size(FS_11)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        let port = this
                                            .settings_port_input
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .parse::<u16>()
                                            .unwrap_or(8899);
                                        let lan = this.backend.proxy_state.config.read().allow_lan;
                                        match this.backend.restart_proxy_on_port(port, lan) {
                                            Ok(p) => this.show_toast(
                                                format!("{} :{p}", tr(l, "已切换监听端口", "Listening on")),
                                                false,
                                                cx,
                                            ),
                                            Err(e) => this.show_toast(format!("{e}"), true, cx),
                                        }
                                    }))
                                    .child(tr(lang, "应用端口", "Apply Port")),
                            )
                            .child(toggle_chip(
                                "tog-lan",
                                tr(lang, "允许局域网接入（手机抓包）", "Allow LAN Devices"),
                                cfg.allow_lan,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let l = this.lang();
                                    let next = !this.backend.proxy_state.config.read().allow_lan;
                                    let port = this
                                        .settings_port_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .parse::<u16>()
                                        .unwrap_or_else(|_| this.backend.current_port());
                                    match this.backend.restart_proxy_on_port(port, next) {
                                        Ok(p) => this.show_toast(
                                            format!("{} :{p}", tr(l, "代理已重启于端口", "Proxy restarted on")),
                                            false,
                                            cx,
                                        ),
                                        Err(e) => this.show_toast(format!("{e}"), true, cx),
                                    }
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(toggle_chip(
                                "tog-ssl",
                                tr(lang, "HTTPS MITM 解密", "HTTPS MITM Decrypt"),
                                cfg.ssl_decrypt_enabled,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let mut c = this.backend.proxy_state.config.write();
                                    c.ssl_decrypt_enabled = !c.ssl_decrypt_enabled;
                                    let _ = c.save();
                                    cx.notify();
                                }),
                            ))
                            .child(toggle_chip(
                                "tog-altsvc",
                                tr(lang, "剥离 Alt-Svc（QUIC 降级 H2 防漏包）", "Strip Alt-Svc (QUIC -> H2)"),
                                cfg.strip_alt_svc,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let mut c = this.backend.proxy_state.config.write();
                                    c.strip_alt_svc = !c.strip_alt_svc;
                                    let _ = c.save();
                                    cx.notify();
                                }),
                            ))
                            .child(toggle_chip(
                                "tog-local",
                                tr(lang, "捕获本机 localhost", "Capture localhost"),
                                cfg.capture_localhost,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let mut c = this.backend.proxy_state.config.write();
                                    c.capture_localhost = !c.capture_localhost;
                                    let _ = c.save();
                                    cx.notify();
                                }),
                            )),
                    ),
            ))
            .child(settings_card(
                tr(lang, "上游代理链（Clash Party / Mihomo TUN / v2rayN）", "Upstream Proxy Chain (Clash / Mihomo TUN Compatible)"),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(9.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(div().flex().gap(px(4.0)).children(
                                [
                                    (UpstreamMode::AutoDetect, tr(lang, "自动探测", "Auto-Detect")),
                                    (UpstreamMode::Direct, tr(lang, "直连", "Direct")),
                                    (UpstreamMode::ManualHttp, tr(lang, "手动 HTTP", "Manual HTTP")),
                                    (UpstreamMode::ManualSocks5, tr(lang, "手动 SOCKS5", "Manual SOCKS5")),
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(ix, (m, label))| {
                                    let active = cfg.upstream.mode == m;
                                    div()
                                        .id(("upmode", ix))
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(R_4)
                                        .cursor_pointer()
                                        .bg(if active { p.row_selected } else { p.control })
                                        .border_1()
                                        .border_color(if active { p.accent.opacity(0.45) } else { p.stroke })
                                        .text_size(FS_11)
                                        .text_color(if active { p.accent } else { p.ink_2 })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let mut c = this.backend.proxy_state.config.write();
                                            c.upstream.mode = m;
                                            let _ = c.save();
                                            cx.notify();
                                        }))
                                        .child(label)
                                }),
                            ))
                            .child(
                                div()
                                    .id("btn-clash-tun-preset")
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.info_soft)
                                    .border_1()
                                    .border_color(p.info.opacity(0.45))
                                    .text_size(FS_11)
                                    .font_weight(WEIGHT_MEDIUM)
                                    .text_color(p.info)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_clash_tun_preset(window, cx);
                                    }))
                                    .child(tr(lang, "一键适配 Clash TUN (:7890)", "Clash TUN Preset (:7890)")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(labeled_field(tr(lang, "主机", "Host"), Input::new(&self.settings_upstream_host).small(), p))
                            .child(div().w(px(90.0)).child(labeled_field(tr(lang, "端口", "Port"), Input::new(&self.settings_upstream_port).small(), p)))
                            .child(div().w(px(120.0)).child(labeled_field(tr(lang, "用户名 (可选)", "User"), Input::new(&self.settings_upstream_user).small(), p)))
                            .child(div().w(px(120.0)).child(labeled_field(tr(lang, "密码 (可选)", "Pass"), Input::new(&self.settings_upstream_pass).small(), p))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(FS_11)
                                    .text_color(p.ink_3)
                                    .child(tr(
                                        lang,
                                        "提示：Clash Party 开 TUN 时直接点「一键适配 Clash TUN (:7890)」即可，内网与 localhost 已自动绕过。",
                                        "Tip: Click Clash TUN Preset when using Clash/Mihomo TUN mode; localhost & LAN automatically bypass.",
                                    )),
                            )
                            .child(
                                div()
                                    .id("btn-save-upstream")
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .rounded(p.control_radius)
                                    .cursor_pointer()
                                    .bg(p.accent)
                                    .text_color(p.on_accent)
                                    .text_size(FS_11)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .flex()
                                    .items_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        let up_host = this.settings_upstream_host.read(cx).value().trim().to_string();
                                        let up_port = this.settings_upstream_port.read(cx).value().trim().parse::<u16>().unwrap_or(7890);
                                        let up_user = this.settings_upstream_user.read(cx).value().to_string();
                                        let up_pass = this.settings_upstream_pass.read(cx).value().to_string();
                                        {
                                            let mut c = this.backend.proxy_state.config.write();
                                            c.upstream.host = up_host;
                                            c.upstream.port = up_port;
                                            c.upstream.username = up_user;
                                            c.upstream.password = up_pass;
                                            let _ = c.save();
                                        }
                                        this.show_toast(tr(l, "上游代理配置已保存", "Upstream settings saved"), false, cx);
                                    }))
                                    .child(tr(lang, "保存上游配置", "Save Upstream")),
                            ),
                    ),
            ))
    }

    fn render_settings_cert(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let cert_ok = *self.backend.cert_installed.lock();
        let cert_path = self.backend.proxy_state.ca.cert_pem_path().display().to_string();
        let proxy_url = format!("http://127.0.0.1:{}", self.backend.current_port());
        let snippets = env_setup_snippets(&proxy_url, self.backend.proxy_state.ca.cert_pem_path());
        let lan_ip = self
            .backend
            .lan_ips
            .first()
            .cloned()
            .unwrap_or_else(|| "127.0.0.1".into());
        let ps_copy = snippets.powershell.clone();
        let java_copy = snippets.java_hint.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(settings_card(
                tr(lang, "HTTPS 根证书（每机独立生成，私钥经 Windows DPAPI 加密）", "HTTPS Root CA Certificate (DPAPI Protected)"),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(9.0))
                    .child(
                        div()
                            .text_size(FS_12)
                            .font_weight(WEIGHT_MEDIUM)
                            .text_color(if cert_ok { p.success } else { p.warning })
                            .child(if cert_ok {
                                tr(lang, "状态：已受 Windows 系统信任，可正常解密 HTTPS 流量。", "Status: Trusted by Windows Root Store.")
                            } else {
                                tr(lang, "状态：尚未安装。点击下方「安装根证书」，在系统确认框中点「是」即可。", "Status: Not installed. Click Install CA and accept the Windows prompt.")
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("set-install-ca")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.accent)
                                    .text_color(p.on_accent)
                                    .text_size(FS_11)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        match this.backend.install_cert() {
                                            Ok(()) => this.show_toast(
                                                tr(l, "Tapline 根证书安装成功", "Tapline Root CA installed"),
                                                false,
                                                cx,
                                            ),
                                            Err(e) => this.show_toast(format!("{e}"), true, cx),
                                        }
                                    }))
                                    .child(tr(lang, "安装根证书", "Install CA")),
                            )
                            .child(
                                div()
                                    .id("set-install-ca-admin")
                                    .px(px(9.0))
                                    .py(px(5.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.control)
                                    .border_1()
                                    .border_color(p.stroke_strong)
                                    .text_size(FS_11)
                                    .text_color(p.ink)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        match this.backend.install_cert_elevated() {
                                            Ok(()) => this.show_toast(
                                                tr(
                                                    l,
                                                    "已启动管理员安装 (LocalMachine\\ROOT)，完成后请点「刷新状态」",
                                                    "Launched UAC certutil install; click Refresh when done",
                                                ),
                                                false,
                                                cx,
                                            ),
                                            Err(e) => this.show_toast(format!("{e}"), true, cx),
                                        }
                                    }))
                                    .child(tr(lang, "管理员安装", "Admin Install")),
                            )
                            .child(
                                div()
                                    .id("set-open-cer")
                                    .px(px(9.0))
                                    .py(px(5.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.control)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .text_size(FS_11)
                                    .text_color(p.ink_2)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        match this.backend.open_cert_file() {
                                            Ok(()) => this.show_toast(
                                                tr(
                                                    l,
                                                    "已打开证书文件：点击「安装证书」→ 选择「受信任的根证书颁发机构」",
                                                    "Opened .cer: click Install Certificate -> Trusted Root",
                                                ),
                                                false,
                                                cx,
                                            ),
                                            Err(e) => this.show_toast(format!("{e}"), true, cx),
                                        }
                                    }))
                                    .child(tr(lang, "打开证书文件", "Open .cer")),
                            )
                            .child(
                                div()
                                    .id("set-refresh-ca")
                                    .px(px(9.0))
                                    .py(px(5.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.control)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .text_size(FS_11)
                                    .text_color(p.ink_2)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        let ok = this.backend.refresh_cert_status();
                                        this.show_toast(
                                            if ok {
                                                tr(l, "已检测到 Tapline 根证书受信任", "Tapline Root CA is trusted")
                                            } else {
                                                tr(l, "尚未在受信任根证书库中检测到", "Tapline Root CA not found yet")
                                            },
                                            !ok,
                                            cx,
                                        );
                                    }))
                                    .child(tr(lang, "刷新状态", "Refresh")),
                            )
                            .child(
                                div()
                                    .id("set-remove-ca")
                                    .px(px(9.0))
                                    .py(px(5.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.control)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .text_size(FS_11)
                                    .text_color(p.ink_2)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        match this.backend.uninstall_cert() {
                                            Ok(_) => this.show_toast(
                                                tr(l, "已卸载 Tapline 根证书", "Removed Tapline CA"),
                                                false,
                                                cx,
                                            ),
                                            Err(e) => this.show_toast(format!("{e}"), true, cx),
                                        }
                                    }))
                                    .child(tr(lang, "卸载", "Uninstall")),
                            ),
                    )
                    .child(
                        div()
                            .mono_text()
                            .text_size(FS_11)
                            .text_color(p.ink_3)
                            .child(format!("PEM: {cert_path}")),
                    ),
            ))
            .child(settings_card(
                tr(lang, "命令行环境与手机抓包", "CLI Environments & Mobile Capture"),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(FS_12)
                            .text_color(p.ink_2)
                            .child(tr(
                                lang,
                                "Node / Python / Go / curl / Java 等命令行工具使用独立证书库，可直接点侧栏「代理终端」一键启动，或复制下方命令：",
                                "CLI tools (Node/Python/Go/Java) use independent CA stores. Use Proxy Terminal or copy snippets below:",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("set-copy-ps")
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.control)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .text_size(FS_11)
                                    .text_color(p.ink)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let l = this.lang();
                                        cx.write_to_clipboard(ClipboardItem::new_string(ps_copy.clone()));
                                        this.show_toast(tr(l, "已复制 PowerShell 代理环境变量脚本", "Copied PowerShell proxy env script"), false, cx);
                                    }))
                                    .child(tr(lang, "复制 PowerShell 代理变量", "Copy PowerShell Env")),
                            )
                            .child(
                                div()
                                    .id("set-copy-java")
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(p.control)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .text_size(FS_11)
                                    .text_color(p.ink)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let l = this.lang();
                                        cx.write_to_clipboard(ClipboardItem::new_string(java_copy.clone()));
                                        this.show_toast(tr(l, "已复制 Java keytool 导入命令", "Copied Java keytool command"), false, cx);
                                    }))
                                    .child(tr(lang, "复制 Java keytool 命令", "Copy Java keytool")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(FS_11)
                            .text_color(p.ink_3)
                            .child(match lang {
                                Language::ZhCn => format!(
                                    "手机局域网代理地址（需先在「代理与网络」中允许局域网接入）：{lan_ip}:{}  ·  注意：Android 7+ 正式版 App 默认不信任用户证书。",
                                    self.backend.current_port()
                                ),
                                Language::EnUs => format!(
                                    "Mobile LAN Address (enable Allow LAN first): {lan_ip}:{}  •  Note: Android 7+ release apps ignore user CAs by default.",
                                    self.backend.current_port()
                                ),
                            }),
                    ),
            ))
    }

    fn render_settings_mcp(
        &self,
        cfg: &tapline_core::AppConfig,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let mcp_running = self.backend.is_mcp_running();
        let mcp_url = format!("http://127.0.0.1:{}/mcp", cfg.mcp.port);
        let mcp_url_copy = mcp_url.clone();
        let mcp_json_copy = tapline_proxy::snippet_json_for_url(&mcp_url);
        let client_statuses = tapline_proxy::list_mcp_client_statuses();

        let readonly_tools = [
            "get_session_overview",
            "list_requests",
            "get_request_detail",
            "search_requests",
            "get_sse_assembled",
            "get_ws_frames",
            "diff_requests",
            "list_rules",
        ];
        let write_tools = [
            "add_map_local_rule",
            "add_rewrite_rule",
            "remove_rule",
            "replay_request",
            "clear_session",
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(settings_card(
                tr(
                    lang,
                    "本地 MCP 服务（让 Antigravity / Claude Code / Codex / Cursor 直接查包）",
                    "Local MCP Server (Connect AI Agents to Live Traffic)",
                ),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(FS_12)
                            .text_color(p.ink_2)
                            .child(tr(
                                lang,
                                "开启后，AI 编码助手可直接查询最近的报错请求、WebSocket 帧、SSE 拼包与双请求 Diff，或在开启写入权限后动态改写/重放接口（默认仅本机回环 + 只读 + 自动脱敏）。",
                                "Allows local AI agents to inspect recent errors, WS frames, SSE streams, and request diffs—or rewrite/replay traffic when write access is enabled (localhost-only, read-only & redacted by default).",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(toggle_chip(
                                "tog-mcp",
                                if mcp_running {
                                    tr(lang, "MCP 运行中", "MCP Running")
                                } else {
                                    tr(lang, "启用 MCP 服务", "Enable MCP Server")
                                },
                                mcp_running,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let l = this.lang();
                                    let next = !this.backend.is_mcp_running();
                                    let port = this
                                        .settings_mcp_port
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .parse::<u16>()
                                        .unwrap_or(19090);
                                    match this.backend.toggle_mcp(next, port) {
                                        Ok(true) => this.show_toast(
                                            format!("MCP 已启动: 127.0.0.1:{port}/mcp"),
                                            false,
                                            cx,
                                        ),
                                        Ok(false) => this.show_toast(
                                            tr(l, "MCP 服务已停止", "MCP stopped"),
                                            false,
                                            cx,
                                        ),
                                        Err(e) => this.show_toast(format!("{e}"), true, cx),
                                    }
                                }),
                            ))
                            .child(div().w(px(88.0)).child(Input::new(&self.settings_mcp_port).small()))
                            .child(toggle_chip(
                                "tog-mcp-redact",
                                tr(lang, "自动脱敏密钥", "Auto-Redact Secrets"),
                                cfg.mcp.auto_redact,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let mut c = this.backend.proxy_state.config.write();
                                    c.mcp.auto_redact = !c.mcp.auto_redact;
                                    let _ = c.save();
                                    cx.notify();
                                }),
                            ))
                            .child(toggle_chip(
                                "tog-mcp-write",
                                tr(lang, "允许写入 / 重放", "Allow Writes & Replay"),
                                cfg.mcp.allow_write,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let mut c = this.backend.proxy_state.config.write();
                                    c.mcp.allow_write = !c.mcp.allow_write;
                                    let _ = c.save();
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .p(px(8.0))
                            .rounded(R_4)
                            .bg(p.surface_raised)
                            .border_1()
                            .border_color(p.stroke)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .mono_text()
                                    .text_size(FS_11)
                                    .text_color(p.ink_2)
                                    .child(format!("Endpoint: {mcp_url}")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .id("copy-mcp-url")
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(R_4)
                                            .cursor_pointer()
                                            .bg(p.control)
                                            .border_1()
                                            .border_color(p.stroke)
                                            .hover(|s| s.bg(p.control_hover))
                                            .text_size(FS_11)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let l = this.lang();
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    mcp_url_copy.clone(),
                                                ));
                                                this.show_toast(
                                                    tr(l, "已复制 MCP 地址", "Copied MCP URL"),
                                                    false,
                                                    cx,
                                                );
                                            }))
                                            .child(tr(lang, "复制地址", "Copy URL")),
                                    )
                                    .child(
                                        div()
                                            .id("copy-mcp-json")
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(R_4)
                                            .cursor_pointer()
                                            .bg(p.control)
                                            .border_1()
                                            .border_color(p.stroke)
                                            .hover(|s| s.bg(p.control_hover))
                                            .text_size(FS_11)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let l = this.lang();
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    mcp_json_copy.clone(),
                                                ));
                                                this.show_toast(
                                                    tr(l, "已复制通用 MCP 配置 JSON", "Copied MCP JSON config"),
                                                    false,
                                                    cx,
                                                );
                                            }))
                                            .child(tr(lang, "复制配置 JSON", "Copy JSON")),
                                    ),
                            ),
                    ),
            ))
            .child(settings_card(
                tr(lang, "一键安装到 AI 编程工具（自动合并配置，随时可卸载）", "One-Click Install to AI Clients (Safe Merge & Reversible)"),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(FS_11)
                            .text_color(p.ink_3)
                            .child(tr(
                                lang,
                                "点击「一键安装」会自动将 tapline 写入对应客户端的 MCP 配置文件（保留原有其他 MCP），并自动启动本地 MCP 服务；安装后在对应 AI 客户端里刷新/重启即可使用。",
                                "Clicking Install merges 'tapline' into the client's MCP config (preserving existing servers) and starts the local MCP server automatically.",
                            )),
                    )
                    .children(client_statuses.into_iter().enumerate().map(|(ix, st)| {
                        let client = st.client;
                        let name = st.name;
                        let path_str = st.config_path.display().to_string();
                        let url_matches = st.installed_url.as_deref() == Some(mcp_url.as_str());
                        let is_installed = st.installed;
                        let detected = st.detected;
                        let status_label = if is_installed && url_matches {
                            tr(lang, "已安装", "Installed")
                        } else if is_installed {
                            tr(lang, "端口待更新", "Port Outdated")
                        } else if detected {
                            tr(lang, "已检测到", "Detected")
                        } else {
                            tr(lang, "未安装", "Not Installed")
                        };

                        div()
                            .id(("mcp-client-row", ix))
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(R_4)
                            .bg(p.surface_raised)
                            .border_1()
                            .border_color(if is_installed && url_matches {
                                p.success.opacity(0.4)
                            } else {
                                p.stroke
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .text_size(FS_12)
                                                    .font_weight(WEIGHT_SEMIBOLD)
                                                    .text_color(p.ink)
                                                    .child(name),
                                            )
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(R_PILL)
                                                    .bg(if is_installed && url_matches {
                                                        p.success_soft
                                                    } else if is_installed {
                                                        p.warning_soft
                                                    } else if detected {
                                                        p.info_soft
                                                    } else {
                                                        p.control
                                                    })
                                                    .text_size(px(10.0))
                                                    .font_weight(WEIGHT_MEDIUM)
                                                    .text_color(if is_installed && url_matches {
                                                        p.success
                                                    } else if is_installed {
                                                        p.warning
                                                    } else if detected {
                                                        p.info
                                                    } else {
                                                        p.ink_3
                                                    })
                                                    .child(status_label),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .mono_text()
                                            .text_size(px(10.5))
                                            .text_color(p.ink_3)
                                            .child(path_str),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .flex_shrink_0()
                                    .when(!is_installed || !url_matches, |btns| {
                                        btns.child(
                                            div()
                                                .id(("mcp-install-btn", ix))
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(R_4)
                                                .cursor_pointer()
                                                .bg(p.accent)
                                                .hover(|s| s.opacity(0.9))
                                                .text_size(FS_11)
                                                .font_weight(WEIGHT_SEMIBOLD)
                                                .text_color(p.on_accent)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let l = this.lang();
                                                    let port = this
                                                        .settings_mcp_port
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .parse::<u16>()
                                                        .unwrap_or(19090);
                                                    let url = format!("http://127.0.0.1:{port}/mcp");
                                                    match tapline_proxy::install_mcp_to_client(client, &url) {
                                                        Ok(_) => {
                                                            let started_note = if !this.backend.is_mcp_running() {
                                                                match this.backend.toggle_mcp(true, port) {
                                                                    Ok(true) => tr(l, "并已启动 MCP 服务", "and started MCP server"),
                                                                    _ => "",
                                                                }
                                                            } else {
                                                                ""
                                                            };
                                                            this.show_toast(
                                                                match l {
                                                                    Language::ZhCn => format!(
                                                                        "已安装到 {name} {started_note}（重启/刷新 {name} 生效）"
                                                                    ),
                                                                    Language::EnUs => format!(
                                                                        "Installed Tapline MCP to {name} {started_note}"
                                                                    ),
                                                                },
                                                                false,
                                                                cx,
                                                            );
                                                        }
                                                        Err(e) => this.show_toast(format!("{e}"), true, cx),
                                                    }
                                                }))
                                                .child(if is_installed {
                                                    tr(lang, "更新端口", "Update Port")
                                                } else {
                                                    tr(lang, "一键安装", "Install")
                                                }),
                                        )
                                    })
                                    .when(is_installed, |btns| {
                                        btns.child(
                                            div()
                                                .id(("mcp-uninstall-btn", ix))
                                                .px(px(9.0))
                                                .py(px(4.0))
                                                .rounded(R_4)
                                                .cursor_pointer()
                                                .bg(p.control)
                                                .border_1()
                                                .border_color(p.stroke_strong)
                                                .hover(|s| s.bg(p.control_hover))
                                                .text_size(FS_11)
                                                .text_color(p.ink_2)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let l = this.lang();
                                                    match tapline_proxy::uninstall_mcp_from_client(client) {
                                                        Ok(_) => this.show_toast(
                                                            match l {
                                                                Language::ZhCn => format!("已从 {name} 卸载 Tapline MCP"),
                                                                Language::EnUs => format!("Removed Tapline MCP from {name}"),
                                                            },
                                                            false,
                                                            cx,
                                                        ),
                                                        Err(e) => this.show_toast(format!("{e}"), true, cx),
                                                    }
                                                }))
                                                .child(tr(lang, "卸载", "Uninstall")),
                                        )
                                    }),
                            )
                    })),
            ))
            .child(settings_card(
                tr(lang, "内置 13 个 MCP 工具能力一览", "Built-in MCP Tools (13)"),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(FS_11)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink_2)
                                    .child(tr(lang, "只读分析工具（默认可用，支持自动脱敏）", "Read-Only Analysis Tools (Always Available)")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .children(readonly_tools.iter().map(|t| {
                                        div()
                                            .px(px(7.0))
                                            .py(px(2.5))
                                            .rounded(R_4)
                                            .bg(p.surface_raised)
                                            .border_1()
                                            .border_color(p.stroke)
                                            .mono_text()
                                            .text_size(px(10.5))
                                            .text_color(p.ink_2)
                                            .child(*t)
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(FS_11)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(if cfg.mcp.allow_write { p.accent } else { p.ink_3 })
                                    .child(if cfg.mcp.allow_write {
                                        tr(lang, "主动调试与写操作工具（已开启写入权限）", "Active Debug & Write Tools (Enabled)")
                                    } else {
                                        tr(lang, "主动调试与写操作工具（需先开启上方「允许写入 / 重放」）", "Active Debug & Write Tools (Enable 'Allow Writes' Above)")
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .children(write_tools.iter().map(|t| {
                                        div()
                                            .px(px(7.0))
                                            .py(px(2.5))
                                            .rounded(R_4)
                                            .bg(if cfg.mcp.allow_write {
                                                p.row_selected
                                            } else {
                                                p.surface_raised
                                            })
                                            .border_1()
                                            .border_color(if cfg.mcp.allow_write {
                                                p.accent.opacity(0.4)
                                            } else {
                                                p.stroke
                                            })
                                            .mono_text()
                                            .text_size(px(10.5))
                                            .text_color(if cfg.mcp.allow_write {
                                                p.accent
                                            } else {
                                                p.ink_3
                                            })
                                            .child(*t)
                                    })),
                            ),
                    ),
            ))
    }

    fn render_settings_general(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let data_dir = tapline_core::AppConfig::data_dir().display().to_string();

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(settings_card(
                tr(lang, "列表列配置、缓存上限与外部编辑器", "Custom Column, Ring Buffer & External Editor"),
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(labeled_field(
                                tr(lang, "自定义 Header 列（例如 X-Trace-Id）", "Custom Header Column"),
                                Input::new(&self.settings_custom_col).small(),
                                p,
                            ))
                            .child(div().w(px(120.0)).child(labeled_field(
                                tr(lang, "最大保留条数", "Max Records"),
                                Input::new(&self.settings_ring_limit).small(),
                                p,
                            )))
                            .child(div().w(px(160.0)).child(labeled_field(
                                tr(lang, "外部编辑器命令", "External Editor"),
                                Input::new(&self.settings_editor_input).small(),
                                p,
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .child(
                                div()
                                    .id("btn-save-settings")
                                    .h(px(28.0))
                                    .px(px(14.0))
                                    .rounded(p.control_radius)
                                    .cursor_pointer()
                                    .bg(p.accent)
                                    .text_color(p.on_accent)
                                    .text_size(FS_12)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .flex()
                                    .items_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        let col = this.settings_custom_col.read(cx).value().trim().to_string();
                                        let limit = this.settings_ring_limit.read(cx).value().trim().parse::<usize>().unwrap_or(5000).clamp(100, 100_000);
                                        let editor = this.settings_editor_input.read(cx).value().trim().to_string();
                                        {
                                            let mut c = this.backend.proxy_state.config.write();
                                            c.custom_header_column = if col.is_empty() { None } else { Some(col) };
                                            c.ring_buffer_limit = limit;
                                            c.external_editor = editor;
                                            let _ = c.save();
                                        }
                                        this.backend.proxy_state.store.set_ring_limit(limit);
                                        this.show_toast(tr(l, "通用设置已保存", "General settings saved"), false, cx);
                                    }))
                                    .child(tr(lang, "保存设置", "Save Settings")),
                            ),
                    ),
            ))
            .child(settings_card(
                tr(lang, "数据与缓存目录", "Data & Storage Directory"),
                p,
                div()
                    .mono_text()
                    .text_size(FS_11)
                    .text_color(p.ink_2)
                    .child(data_dir),
            ))
    }
}

fn labeled_field(label: &'static str, input: impl IntoElement, p: Palette) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(FS_11).text_color(p.ink_3).child(label))
        .child(input)
}

fn settings_card(title: &'static str, p: Palette, content: impl IntoElement) -> impl IntoElement {
    div()
        .p(px(14.0))
        .rounded(p.control_radius)
        .bg(p.surface_raised)
        .border_1()
        .border_color(p.stroke)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(FS_12)
                .font_weight(WEIGHT_SEMIBOLD)
                .text_color(p.ink)
                .child(title),
        )
        .child(content)
}

fn choice_pill(
    id: &'static str,
    label: &'static str,
    active: bool,
    p: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(10.0))
        .rounded(R_4)
        .cursor_pointer()
        .border_1()
        .border_color(if active { p.accent } else { p.stroke })
        .bg(if active { p.row_selected } else { p.control })
        .hover(move |s| s.bg(p.control_hover))
        .flex()
        .items_center()
        .text_size(FS_11)
        .font_weight(if active { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
        .text_color(if active { p.accent } else { p.ink_2 })
        .on_click(on_click)
        .child(label)
}

fn toggle_chip(
    id: &'static str,
    label: &'static str,
    active: bool,
    p: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(9.0))
        .rounded(R_4)
        .cursor_pointer()
        .border_1()
        .border_color(if active { p.accent.opacity(0.5) } else { p.stroke })
        .bg(if active { p.row_selected } else { p.control })
        .flex()
        .items_center()
        .gap(px(5.0))
        .text_size(FS_11)
        .text_color(if active { p.accent } else { p.ink_2 })
        .on_click(on_click)
        .child(
            div()
                .size(px(6.0))
                .rounded_full()
                .bg(if active { p.accent } else { p.ink_3 }),
        )
        .child(label)
}

fn render_diff_section(title: &'static str, lines: &[DiffLine], p: Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(FS_11)
                .font_weight(WEIGHT_SEMIBOLD)
                .text_color(p.ink_3)
                .child(title),
        )
        .child(
            div()
                .rounded(p.control_radius)
                .bg(p.surface)
                .border_1()
                .border_color(p.stroke)
                .overflow_hidden()
                .children(lines.iter().take(250).map(|line| {
                    let (bg, fg, prefix) = match line.tag {
                        DiffTag::Equal => (gpui_kit::transparent_black(), p.ink_2, " "),
                        DiffTag::Delete => (p.danger_soft, p.danger, "-"),
                        DiffTag::Insert => (p.success_soft, p.success, "+"),
                    };
                    div()
                        .px(px(8.0))
                        .py(px(1.5))
                        .bg(bg)
                        .mono_text()
                        .text_size(FS_11)
                        .text_color(fg)
                        .child(format!("{prefix} {}", line.text))
                })),
        )
}
