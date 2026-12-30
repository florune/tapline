use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{SidebarMode, TaplineApp};
use crate::assets::lucide;
use crate::i18n::tr;
use crate::theme::{FS_11, FS_12, Palette, R_4, TaplineFont, WEIGHT_MEDIUM, WEIGHT_SEMIBOLD};

impl TaplineApp {
    pub(crate) fn render_sidebar_card(
        &self,
        p: Palette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let active_sid = self.backend.proxy_state.store.active_session_id();
        let has_focus = self.cached_domains.iter().any(|d| d.focused);
        let ignored_count = self.cached_domains.iter().filter(|d| d.ignored).count();

        div()
            .size_full()
            .pr(px(3.0))
            .child(
                div()
                    .size_full()
                    .rounded(p.card_radius)
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.stroke)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    // 1. Sessions Strip
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(p.stroke)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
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
                                            .child(tr(lang, "会话列表", "SESSIONS")),
                                    )
                                    .child(
                                        div()
                                            .id("btn-new-session")
                                            .cursor_pointer()
                                            .px(px(5.0))
                                            .py(px(2.0))
                                            .rounded(R_4)
                                            .hover(|s| s.bg(p.control_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(3.0))
                                            .text_size(FS_11)
                                            .text_color(p.ink_2)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let l = this.lang();
                                                let count = this.cached_sessions.len() + 1;
                                                let name = match l {
                                                    tapline_core::Language::ZhCn => {
                                                        format!("会话 {count}")
                                                    }
                                                    tapline_core::Language::EnUs => {
                                                        format!("Session {count}")
                                                    }
                                                };
                                                this.backend
                                                    .proxy_state
                                                    .store
                                                    .create_session(Some(name));
                                                this.selected_id = None;
                                                this.compare_id = None;
                                                this.refresh_all_snapshots(cx);
                                            }))
                                            .child(lucide("plus").xsmall())
                                            .child(tr(lang, "新建", "New")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(4.0))
                                    .children(self.cached_sessions.iter().map(|sess| {
                                        let is_active = sess.id == active_sid;
                                        let sid = sess.id;
                                        let can_close = self.cached_sessions.len() > 1;
                                        let display_name = if sess.name == "Session 1"
                                            && lang == tapline_core::Language::ZhCn
                                        {
                                            "会话 1".to_string()
                                        } else {
                                            sess.name.clone()
                                        };
                                        div()
                                            .id(("sess-tab", sid))
                                            .h(px(24.0))
                                            .px(px(7.0))
                                            .rounded(R_4)
                                            .cursor_pointer()
                                            .border_1()
                                            .border_color(if is_active {
                                                p.accent.opacity(0.45)
                                            } else {
                                                p.stroke
                                            })
                                            .bg(if is_active { p.row_selected } else { p.control })
                                            .hover(|s| s.bg(p.control_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .text_size(FS_11)
                                            .text_color(if is_active { p.ink } else { p.ink_2 })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.backend
                                                    .proxy_state
                                                    .store
                                                    .set_active_session(sid);
                                                this.selected_id = None;
                                                this.compare_id = None;
                                                this.refresh_all_snapshots(cx);
                                            }))
                                            .child(format!("{display_name} ({})", sess.record_count))
                                            .when(can_close, |el| {
                                                el.child(
                                                    div()
                                                        .id(("sess-close", sid))
                                                        .p(px(1.0))
                                                        .rounded(px(3.0))
                                                        .hover(|s| s.bg(p.control_active))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.backend
                                                                    .proxy_state
                                                                    .store
                                                                    .close_session(sid);
                                                                this.selected_id = None;
                                                                this.refresh_all_snapshots(cx);
                                                            },
                                                        ))
                                                        .child(lucide("x").xsmall().text_color(p.ink_3)),
                                                )
                                            })
                                    })),
                            ),
                    )
                    // 2. Segmented Mode Switch
                    .child(
                        div().px(px(8.0)).py(px(8.0)).child(
                            div()
                                .p(px(2.0))
                                .rounded(p.control_radius)
                                .bg(p.surface_raised)
                                .border_1()
                                .border_color(p.stroke)
                                .flex()
                                .gap(px(2.0))
                                .child(self.seg_mode_btn(tr(lang, "应用", "Apps"), SidebarMode::Apps, p, cx))
                                .child(self.seg_mode_btn(tr(lang, "域名", "Domains"), SidebarMode::Domains, p, cx))
                                .child(self.seg_mode_btn(tr(lang, "星标", "Starred"), SidebarMode::Starred, p, cx)),
                        ),
                    )
                    // Focus active banner
                    .when(has_focus, |el| {
                        el.child(
                            div()
                                .mx(px(8.0))
                                .mb(px(6.0))
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(R_4)
                                .bg(p.info_soft)
                                .border_1()
                                .border_color(p.info.opacity(0.35))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(FS_11)
                                .text_color(p.info)
                                .child(tr(lang, "聚焦模式已开启", "Focus mode active"))
                                .child(
                                    div()
                                        .id("btn-clear-focus")
                                        .cursor_pointer()
                                        .font_weight(WEIGHT_SEMIBOLD)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.backend.proxy_state.store.clear_focus();
                                            this.refresh_all_snapshots(cx);
                                        }))
                                        .child(tr(lang, "重置", "Reset")),
                                ),
                        )
                    })
                    // Ignored domains active banner (so hidden domains are always 1-click reversible!)
                    .when(ignored_count > 0, |el| {
                        el.child(
                            div()
                                .mx(px(8.0))
                                .mb(px(6.0))
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(R_4)
                                .bg(p.warning_soft)
                                .border_1()
                                .border_color(p.warning.opacity(0.35))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(FS_11)
                                .text_color(p.warning)
                                .child(match lang {
                                    tapline_core::Language::ZhCn => {
                                        format!("已隐藏 {ignored_count} 个域名")
                                    }
                                    tapline_core::Language::EnUs => {
                                        format!("{ignored_count} host(s) hidden")
                                    }
                                })
                                .child(
                                    div()
                                        .id("btn-clear-ignored")
                                        .cursor_pointer()
                                        .font_weight(WEIGHT_SEMIBOLD)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.backend.proxy_state.store.clear_ignored();
                                            this.refresh_all_snapshots(cx);
                                        }))
                                        .child(tr(lang, "全部恢复", "Restore")),
                                ),
                        )
                    })
                    // 3. Scrollable Group Tree
                    .child(
                        div()
                            .id("sidebar-tree-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(6.0))
                            .pb(px(8.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(self.render_sidebar_all_item(p, cx))
                            .children(match self.sidebar_mode {
                                SidebarMode::Apps => self.render_app_items(p, cx),
                                SidebarMode::Domains => self.render_domain_items(p, cx),
                                SidebarMode::Starred => vec![
                                    div()
                                        .px(px(10.0))
                                        .py(px(12.0))
                                        .text_size(FS_12)
                                        .text_color(p.ink_3)
                                        .child(tr(
                                            lang,
                                            "仅显示当前会话中已加星标的请求。",
                                            "Showing starred requests in the active session.",
                                        ))
                                        .into_any_element(),
                                ],
                            }),
                    ),
            )
    }

    fn seg_mode_btn(
        &self,
        label: &'static str,
        mode: SidebarMode,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.sidebar_mode == mode;
        div()
            .id(("seg-mode", mode as usize))
            .flex_1()
            .h(px(24.0))
            .rounded(R_4)
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .bg(if active { p.control_active } else { gpui_kit::transparent_black() })
            .text_size(FS_11)
            .font_weight(if active { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
            .text_color(if active { p.ink } else { p.ink_2 })
            .hover(|s| s.bg(p.control_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.sidebar_mode = mode;
                this.selected_app = None;
                this.selected_host = None;
                this.refresh_filtered_view(cx);
            }))
            .child(label)
    }

    fn render_sidebar_all_item(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let active = self.selected_app.is_none() && self.selected_host.is_none();
        div()
            .id("nav-all-traffic")
            .h(px(28.0))
            .px(px(8.0))
            .rounded(p.control_radius)
            .cursor_pointer()
            .relative()
            .bg(if active { p.row_selected } else { gpui_kit::transparent_black() })
            .hover(|s| s.bg(p.row_hover))
            .flex()
            .items_center()
            .justify_between()
            .on_click(cx.listener(|this, _, _, cx| {
                this.selected_app = None;
                this.selected_host = None;
                this.refresh_filtered_view(cx);
            }))
            .when(active, |el| {
                el.child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(6.0))
                        .bottom(px(6.0))
                        .w(px(3.0))
                        .rounded(px(2.0))
                        .bg(p.accent),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .text_size(FS_12)
                    .font_weight(if active { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
                    .text_color(if active { p.ink } else { p.ink_2 })
                    .child(lucide("layers").xsmall().text_color(p.accent))
                    .child(tr(lang, "全部流量", "All Traffic")),
            )
            .child(
                div()
                    .mono_text()
                    .text_size(FS_11)
                    .text_color(p.ink_3)
                    .child(self.cached_stats.total_in_session.to_string()),
            )
    }

    fn render_app_items(&self, p: Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.cached_apps
            .iter()
            .enumerate()
            .map(|(ix, app)| {
                let is_sel = self
                    .selected_app
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&app.name));
                let name = app.name.clone();
                div()
                    .id(("app-row", ix))
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(p.control_radius)
                    .cursor_pointer()
                    .relative()
                    .bg(if is_sel { p.row_selected } else { gpui_kit::transparent_black() })
                    .hover(|s| s.bg(p.row_hover))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_host = None;
                        if this.selected_app.as_deref() == Some(name.as_str()) {
                            this.selected_app = None;
                        } else {
                            this.selected_app = Some(name.clone());
                        }
                        this.refresh_filtered_view(cx);
                    }))
                    .when(is_sel, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left(px(0.0))
                                .top(px(6.0))
                                .bottom(px(6.0))
                                .w(px(3.0))
                                .rounded(px(2.0))
                                .bg(p.accent),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(lucide("app-window").xsmall().text_color(p.ink_3))
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_size(FS_12)
                                    .text_color(if is_sel { p.ink } else { p.ink_2 })
                                    .child(app.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .when(app.error_count > 0, |el| {
                                el.child(div().size(px(6.0)).rounded_full().bg(p.danger))
                            })
                            .child(
                                div()
                                    .mono_text()
                                    .text_size(FS_11)
                                    .text_color(p.ink_3)
                                    .child(app.count.to_string()),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn render_domain_items(&self, p: Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.cached_domains
            .iter()
            .enumerate()
            .map(|(ix, dom)| {
                let is_sel = self
                    .selected_host
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&dom.host));
                let host_click = dom.host.clone();
                let host_pin = dom.host.clone();
                let host_focus = dom.host.clone();
                let host_ignore = dom.host.clone();

                div()
                    .id(("dom-row", ix))
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(p.control_radius)
                    .cursor_pointer()
                    .relative()
                    .bg(if is_sel { p.row_selected } else { gpui_kit::transparent_black() })
                    .hover(|s| s.bg(p.row_hover))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(4.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_app = None;
                        if this.selected_host.as_deref() == Some(host_click.as_str()) {
                            this.selected_host = None;
                        } else {
                            this.selected_host = Some(host_click.clone());
                        }
                        this.refresh_filtered_view(cx);
                    }))
                    .when(is_sel, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left(px(0.0))
                                .top(px(6.0))
                                .bottom(px(6.0))
                                .w(px(3.0))
                                .rounded(px(2.0))
                                .bg(p.accent),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                lucide(if dom.pinned { "pin" } else { "globe" })
                                    .xsmall()
                                    .text_color(if dom.focused {
                                        p.info
                                    } else if dom.pinned {
                                        p.warning
                                    } else {
                                        p.ink_3
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_size(FS_12)
                                    .text_color(if dom.ignored {
                                        p.ink_3
                                    } else if is_sel {
                                        p.ink
                                    } else {
                                        p.ink_2
                                    })
                                    .child(dom.host.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .id(("dom-pin", ix))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|s| s.bg(p.control_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.backend.proxy_state.store.toggle_pin_host(&host_pin);
                                        this.refresh_all_snapshots(cx);
                                    }))
                                    .child(
                                        lucide("pin")
                                            .xsmall()
                                            .text_color(if dom.pinned { p.warning } else { p.ink_3 }),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("dom-focus", ix))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|s| s.bg(p.control_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.backend
                                            .proxy_state
                                            .store
                                            .toggle_focus_host(&host_focus);
                                        this.refresh_all_snapshots(cx);
                                    }))
                                    .child(
                                        lucide("crosshair").xsmall().text_color(if dom.focused {
                                            p.info
                                        } else {
                                            p.ink_3
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("dom-ign", ix))
                                    .p(px(2.0))
                                    .rounded(px(3.0))
                                    .hover(|s| s.bg(p.control_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.backend
                                            .proxy_state
                                            .store
                                            .toggle_ignore_host(&host_ignore);
                                        this.refresh_all_snapshots(cx);
                                    }))
                                    .child(
                                        lucide("eye-off").xsmall().text_color(if dom.ignored {
                                            p.danger
                                        } else {
                                            p.ink_3
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .mono_text()
                                    .text_size(FS_11)
                                    .text_color(p.ink_3)
                                    .child(dom.count.to_string()),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    }
}
