use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tapline_core::{Language, LayoutMode};

use crate::app::{ActiveDrawer, MainPage, SettingsSection, TaplineApp};
use crate::assets::{app_logo, lucide};
use crate::i18n::tr;
use crate::theme::{
    FS_11, FS_12, FS_13, Palette, R_PILL, TITLE_BAR_H, TaplineFont, WEIGHT_MEDIUM, WEIGHT_SEMIBOLD,
};

const CAPTION_W: f32 = 46.0;
const CAPTION_H: f32 = 32.0;

impl TaplineApp {
    pub(crate) fn render_title_bar(
        &self,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let recording = self.backend.proxy_state.is_recording();
        let sys_proxy_on = self.backend.is_system_proxy_active();
        let port = self.backend.current_port();
        let cert_ok = *self.backend.cert_installed.lock();
        let is_traffic = self.page == MainPage::Traffic;
        let upstream_label = self
            .backend
            .proxy_state
            .detected_upstream
            .read()
            .as_ref()
            .map(|u| format!("→ :{}", u.port));

        div()
            .id("tapline-titlebar")
            .h(TITLE_BAR_H)
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(p.canvas)
            .pl(px(14.0))
            // Left: Brand + Essential Capture Controls (Capture & System Proxy)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .pr(px(4.0))
                            .window_control_area(WindowControlArea::Drag)
                            .child(app_logo(px(19.0)))
                            .child(
                                div()
                                    .text_size(FS_13)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink)
                                    .child("Tapline"),
                            ),
                    )
                    // Record / Pause pill
                    .child(
                        div()
                            .id("btn-record")
                            .h(px(26.0))
                            .px(px(9.0))
                            .rounded(R_PILL)
                            .cursor_pointer()
                            .border_1()
                            .border_color(if recording { p.danger.opacity(0.45) } else { p.stroke })
                            .bg(if recording { p.danger_soft } else { p.control })
                            .hover(|s| s.bg(p.control_hover))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(FS_11)
                            .font_weight(WEIGHT_MEDIUM)
                            .text_color(if recording { p.danger } else { p.ink_2 })
                            .on_click(cx.listener(|this, _, _, cx| {
                                let l = this.lang();
                                let next = !this.backend.proxy_state.is_recording();
                                this.backend.proxy_state.set_recording(next);
                                this.show_toast(
                                    if next {
                                        tr(l, "已恢复抓包", "Capture resumed")
                                    } else {
                                        tr(l, "已暂停抓包", "Capture paused")
                                    },
                                    false,
                                    cx,
                                );
                            }))
                            .child(
                                div()
                                    .size(px(6.0))
                                    .rounded_full()
                                    .bg(if recording { p.danger } else { p.ink_3 }),
                            )
                            .child(if recording {
                                tr(lang, "录制中", "Capture")
                            } else {
                                tr(lang, "已暂停", "Paused")
                            }),
                    )
                    // System Proxy toggle pill
                    .child(
                        div()
                            .id("btn-sysproxy")
                            .h(px(26.0))
                            .px(px(9.0))
                            .rounded(R_PILL)
                            .cursor_pointer()
                            .border_1()
                            .border_color(if sys_proxy_on {
                                p.success.opacity(0.45)
                            } else {
                                p.stroke
                            })
                            .bg(if sys_proxy_on { p.success_soft } else { p.control })
                            .hover(|s| s.bg(p.control_hover))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(FS_11)
                            .font_weight(WEIGHT_MEDIUM)
                            .text_color(if sys_proxy_on { p.success } else { p.ink_2 })
                            .on_click(cx.listener(|this, _, _, cx| {
                                let l = this.lang();
                                match this.backend.toggle_system_proxy() {
                                    Ok(true) => this.show_toast(
                                        match l {
                                            Language::ZhCn => format!(
                                                "系统代理已接管 → 127.0.0.1:{}",
                                                this.backend.current_port()
                                            ),
                                            Language::EnUs => format!(
                                                "System proxy active -> 127.0.0.1:{}",
                                                this.backend.current_port()
                                            ),
                                        },
                                        false,
                                        cx,
                                    ),
                                    Ok(false) => this.show_toast(
                                        tr(l, "系统代理已无损恢复", "System proxy restored cleanly"),
                                        false,
                                        cx,
                                    ),
                                    Err(e) => this.show_toast(
                                        format!("{} {e}", tr(l, "系统代理切换失败:", "Proxy error:")),
                                        true,
                                        cx,
                                    ),
                                }
                            }))
                            .child(
                                div()
                                    .size(px(6.0))
                                    .rounded_full()
                                    .bg(if sys_proxy_on { p.success } else { p.ink_3 }),
                            )
                            .child(format!(
                                "{} :{port}{}",
                                tr(lang, "系统代理", "Proxy"),
                                upstream_label
                                    .as_deref()
                                    .map(|u| format!(" {u}"))
                                    .unwrap_or_default()
                            )),
                    ),
            )
            // Center: Search Bar on Traffic Page, clean drag title on other pages
            .child(
                div()
                    .flex_1()
                    .min_w(px(140.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(12.0))
                    .window_control_area(WindowControlArea::Drag)
                    .child(if is_traffic {
                        div()
                            .w_full()
                            .max_w(px(500.0))
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(p.control_radius)
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.stroke_strong)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(lucide("search").xsmall().text_color(p.ink_3))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .mono_text()
                                    .text_size(FS_12)
                                    .child(Input::new(&self.filter_input).appearance(false).xsmall()),
                            )
                            .when(!self.filter_query.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id("btn-clear-filter")
                                        .cursor_pointer()
                                        .p(px(2.0))
                                        .rounded(px(4.0))
                                        .hover(|s| s.bg(p.control_hover))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.filter_input.update(cx, |s, cx| {
                                                s.set_value(String::new(), window, cx)
                                            });
                                            this.filter_query = tapline_core::FilterQuery::default();
                                            this.refresh_filtered_view(cx);
                                        }))
                                        .child(lucide("x").xsmall().text_color(p.ink_2)),
                                )
                            })
                            .child(
                                div()
                                    .id("btn-filter-builder")
                                    .h(px(20.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .bg(if self.filter_builder_open {
                                        p.row_selected
                                    } else {
                                        p.control
                                    })
                                    .border_1()
                                    .border_color(if self.filter_builder_open {
                                        p.accent.opacity(0.5)
                                    } else {
                                        p.stroke
                                    })
                                    .hover(|s| s.bg(p.control_hover))
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .text_size(px(10.5))
                                    .text_color(if self.filter_builder_open {
                                        p.accent
                                    } else {
                                        p.ink_2
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.filter_builder_open = !this.filter_builder_open;
                                        cx.notify();
                                    }))
                                    .child(lucide("plus").xsmall())
                                    .child(tr(lang, "条件", "Filter")),
                            )
                            .into_any_element()
                    } else {
                        let page_title = match self.page {
                            MainPage::Rules => tr(lang, "规则与拦截中心", "Rules & Interception"),
                            MainPage::Mobile => tr(lang, "手机扫码抓包", "Mobile Capture"),
                            MainPage::Search => tr(lang, "全局搜包", "Global Search"),
                            MainPage::Codec => tr(lang, "编解码与 JWT 工具", "Codec & JWT"),
                            MainPage::Settings => tr(lang, "设置", "Settings"),
                            MainPage::Traffic => "",
                        };
                        div()
                            .text_size(FS_12)
                            .font_weight(WEIGHT_MEDIUM)
                            .text_color(p.ink_3)
                            .child(page_title)
                            .into_any_element()
                    }),
            )
            // Right: Calm Minimal Actions (Cert badge if needed, Traffic controls)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .flex_shrink_0()
                    .pr(px(8.0))
                    // CA Cert status badge: prominent amber when missing, quiet green check when trusted
                    .child(
                        div()
                            .id("btn-cert-status")
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(p.control_radius)
                            .cursor_pointer()
                            .border_1()
                            .border_color(if cert_ok {
                                gpui_kit::transparent_black()
                            } else {
                                p.warning.opacity(0.5)
                            })
                            .bg(if cert_ok {
                                gpui_kit::transparent_black()
                            } else {
                                p.warning_soft
                            })
                            .hover(|s| s.bg(p.control_hover))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(FS_11)
                            .text_color(if cert_ok { p.success } else { p.warning })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_settings(SettingsSection::Certificate, cx);
                            }))
                            .child(
                                lucide(if cert_ok { "shield-check" } else { "shield-alert" })
                                    .xsmall(),
                            )
                            .child(if cert_ok {
                                tr(lang, "证书已信", "CA OK")
                            } else {
                                tr(lang, "安装证书", "Install CA")
                            }),
                    )
                    .when(is_traffic, |el| {
                        el.child(icon_btn(
                            "btn-sidebar",
                            "panel-left",
                            p,
                            self.sidebar_visible,
                            cx.listener(|this, _, _, cx| {
                                this.sidebar_visible = !this.sidebar_visible;
                                cx.notify();
                            }),
                        ))
                        .child(icon_btn(
                            "btn-clear-all",
                            "trash",
                            p,
                            false,
                            cx.listener(|this, _, _, cx| {
                                let l = this.lang();
                                this.backend.proxy_state.store.clear_active_session();
                                this.selected_id = None;
                                this.compare_id = None;
                                this.refresh_all_snapshots(cx);
                                this.show_toast(
                                    tr(l, "已清空当前会话", "Cleared active session"),
                                    false,
                                    cx,
                                );
                            }),
                        ))
                        .child(icon_btn(
                            "btn-layout",
                            if self.layout == LayoutMode::SplitRight {
                                "panel-right"
                            } else {
                                "panel-bottom"
                            },
                            p,
                            false,
                            cx.listener(|this, _, _, cx| this.toggle_layout(cx)),
                        ))
                    }),
            )
            // Native Windows 11 46x32 caption buttons
            .child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_start()
                    .child(caption_btn(
                        "cap-min",
                        WindowControlArea::Min,
                        "window-minimize",
                        p.ink,
                        p.control_hover,
                        p.ink,
                    ))
                    .child(caption_btn(
                        "cap-max",
                        WindowControlArea::Max,
                        if window.is_maximized() {
                            "window-restore"
                        } else {
                            "window-maximize"
                        },
                        p.ink,
                        p.control_hover,
                        p.ink,
                    ))
                    .child(caption_btn(
                        "cap-close",
                        WindowControlArea::Close,
                        "window-close",
                        p.ink,
                        p.close_red,
                        rgb(0xffffff).into(),
                    )),
            )
    }

    /// Windows 11 Fluent Left Activity Rail (Argus / Reqable style):
    /// switches full-window workspace pages cleanly with zero modal jumping.
    pub(crate) fn render_activity_rail(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let active_rules = self
            .backend
            .proxy_state
            .config
            .read()
            .rules
            .active_rule_count();
        let cert_ok = *self.backend.cert_installed.lock();
        let pending_lan_count = self.backend.proxy_state.pending_lan_ips.read().len();
        let allow_lan = self.backend.proxy_state.config.read().allow_lan;

        div()
            .w(px(58.0))
            .flex_shrink_0()
            .h_full()
            .px(px(5.0))
            .py(px(4.0))
            .flex()
            .flex_col()
            .justify_between()
            .items_center()
            // Top primary workspace views
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(rail_btn(
                        "rail-traffic",
                        "activity",
                        tr(lang, "抓包", "Traffic"),
                        self.page == MainPage::Traffic,
                        None,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.page = MainPage::Traffic;
                            this.drawer = ActiveDrawer::None;
                            cx.notify();
                        }),
                    ))
                    .child(rail_btn(
                        "rail-rules",
                        "sliders-horizontal",
                        tr(lang, "规则", "Rules"),
                        self.page == MainPage::Rules,
                        (active_rules > 0).then_some(active_rules),
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.page = MainPage::Rules;
                            this.drawer = ActiveDrawer::None;
                            cx.notify();
                        }),
                    ))
                    .child(rail_btn(
                        "rail-mobile",
                        "smartphone",
                        tr(lang, "手机", "Mobile"),
                        self.page == MainPage::Mobile,
                        (pending_lan_count > 0).then_some(pending_lan_count),
                        allow_lan && pending_lan_count == 0,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.backend.refresh_lan_interfaces();
                            this.page = MainPage::Mobile;
                            this.drawer = ActiveDrawer::None;
                            cx.notify();
                        }),
                    ))
                    .child(rail_btn(
                        "rail-search",
                        "search",
                        tr(lang, "搜包", "Search"),
                        self.page == MainPage::Search,
                        None,
                        false,
                        p,
                        cx.listener(|this, _, window, cx| {
                            this.page = MainPage::Search;
                            this.drawer = ActiveDrawer::None;
                            this.search_input.update(cx, |s, cx| s.focus(window, cx));
                            cx.notify();
                        }),
                    ))
                    .child(rail_btn(
                        "rail-codec",
                        "binary",
                        tr(lang, "编解码", "Codec"),
                        self.page == MainPage::Codec,
                        None,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.page = MainPage::Codec;
                            this.drawer = ActiveDrawer::None;
                            cx.notify();
                        }),
                    )),
            )
            // Bottom utilities: Proxy Terminal & Settings
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(rail_btn(
                        "rail-terminal",
                        "terminal",
                        tr(lang, "终端", "CLI"),
                        false,
                        None,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            let l = this.lang();
                            match this.backend.launch_terminal() {
                                Ok(()) => this.show_toast(
                                    tr(l, "已启动代理终端（CLI 流量自动进 Tapline）", "Launched proxy terminal"),
                                    false,
                                    cx,
                                ),
                                Err(e) => this.show_toast(
                                    format!("{} {e}", tr(l, "启动终端失败:", "Terminal failed:")),
                                    true,
                                    cx,
                                ),
                            }
                        }),
                    ))
                    .child(rail_btn(
                        "rail-settings",
                        "settings",
                        tr(lang, "设置", "Settings"),
                        self.page == MainPage::Settings,
                        None,
                        !cert_ok,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.page = MainPage::Settings;
                            this.drawer = ActiveDrawer::None;
                            cx.notify();
                        }),
                    )),
            )
    }
}

#[allow(clippy::too_many_arguments)]
fn rail_btn(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    active: bool,
    badge: Option<usize>,
    warn_dot: bool,
    p: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .h(px(48.0))
        .rounded(p.control_radius)
        .cursor_pointer()
        .relative()
        .bg(if active {
            p.row_selected
        } else {
            gpui_kit::transparent_black()
        })
        .hover(move |s| s.bg(if active { p.row_selected } else { p.row_hover }))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(3.0))
        .on_click(on_click)
        .when(active, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(11.0))
                    .bottom(px(11.0))
                    .w(px(3.0))
                    .rounded(px(2.0))
                    .bg(p.accent),
            )
        })
        .child(
            lucide(icon_name)
                .small()
                .text_color(if active { p.accent } else { p.ink_2 }),
        )
        .child(
            div()
                .text_size(px(10.0))
                .font_weight(if active { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
                .text_color(if active { p.ink } else { p.ink_3 })
                .child(label),
        )
        .when_some(badge, |el, n| {
            el.child(
                div()
                    .absolute()
                    .top(px(4.0))
                    .right(px(5.0))
                    .px(px(4.0))
                    .rounded(R_PILL)
                    .bg(p.accent)
                    .mono_text()
                    .text_size(px(9.0))
                    .font_weight(WEIGHT_SEMIBOLD)
                    .text_color(p.on_accent)
                    .child(n.to_string()),
            )
        })
        .when(warn_dot, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(7.0))
                    .right(px(10.0))
                    .size(px(6.0))
                    .rounded_full()
                    .bg(p.warning),
            )
        })
}

fn icon_btn(
    id: &'static str,
    icon_name: &'static str,
    p: Palette,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(28.0))
        .rounded(p.control_radius)
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .bg(if active { p.row_selected } else { gpui_kit::transparent_black() })
        .text_color(if active { p.accent } else { p.ink_2 })
        .hover(move |s| s.bg(p.control_hover).text_color(p.ink))
        .on_click(on_click)
        .child(lucide(icon_name).xsmall())
}

fn caption_btn(
    id: &'static str,
    area: WindowControlArea,
    icon_name: &'static str,
    ink: Hsla,
    hover_bg: Hsla,
    hover_ink: Hsla,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(CAPTION_W))
        .h(px(CAPTION_H))
        .flex()
        .items_center()
        .justify_center()
        .text_color(ink)
        .hover(move |s| s.bg(hover_bg).text_color(hover_ink))
        .window_control_area(area)
        .child(lucide(icon_name).xsmall())
}
