use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tapline_core::body::format_bytes;
use tapline_core::{Language, QuickFilter, RecordState, RowColor};
use tapline_proxy::BreakpointDecision;

use crate::app::{ActiveDrawer, TaplineApp};
use crate::assets::lucide;
use crate::i18n::{quick_filter_label, tr};
use crate::theme::{FS_11, FS_12, Palette, R_4, R_PILL, TaplineFont, WEIGHT_MEDIUM, WEIGHT_SEMIBOLD};

impl TaplineApp {
    pub(crate) fn render_traffic_card(
        &self,
        p: Palette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let custom_col = self
            .backend
            .proxy_state
            .config
            .read()
            .custom_header_column
            .clone();
        let port_conflict = self.backend.port_conflict_msg.lock().clone();
        let pending_lan: Vec<String> = self.backend.proxy_state.pending_lan_ips.read().clone();
        let count = self.cached_records.len();

        div()
            .size_full()
            .px(px(3.0))
            .child(
                div()
                    .relative()
                    .size_full()
                    .rounded(p.card_radius)
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.stroke)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    // 1. Quick Filter Chips Bar
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .border_b_1()
                            .border_color(p.stroke)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(4.0))
                                    .children(
                                        [
                                            QuickFilter::All,
                                            QuickFilter::Json,
                                            QuickFilter::Sse,
                                            QuickFilter::WebSocket,
                                            QuickFilter::Errors,
                                            QuickFilter::Slow,
                                        ]
                                        .into_iter()
                                        .map(|qf| {
                                            let active = self.quick_filter == qf;
                                            let lbl = if qf == QuickFilter::Slow {
                                                tr(lang, "慢请求", "Slow")
                                            } else {
                                                quick_filter_label(lang, qf)
                                            };
                                            div()
                                                .id(("qchip", qf as usize))
                                                .h(px(22.0))
                                                .px(px(7.0))
                                                .rounded(R_PILL)
                                                .cursor_pointer()
                                                .border_1()
                                                .border_color(if active {
                                                    p.accent.opacity(0.45)
                                                } else {
                                                    p.stroke
                                                })
                                                .bg(if active { p.row_selected } else { p.control })
                                                .hover(|s| s.bg(p.control_hover))
                                                .flex()
                                                .items_center()
                                                .text_size(FS_11)
                                                .font_weight(if active {
                                                    WEIGHT_SEMIBOLD
                                                } else {
                                                    WEIGHT_MEDIUM
                                                })
                                                .text_color(if active { p.accent } else { p.ink_2 })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.quick_filter = qf;
                                                    this.refresh_filtered_view(cx);
                                                }))
                                                .child(lbl)
                                        }),
                                    )
                                    // Divider + 1-click method / noise-exclusion toggles
                                    .child(div().w(px(1.0)).h(px(14.0)).mx(px(2.0)).bg(p.stroke))
                                    .child(self.quick_token_chip(
                                        "qt-get",
                                        "GET",
                                        "method:GET",
                                        p,
                                        cx,
                                    ))
                                    .child(self.quick_token_chip(
                                        "qt-post",
                                        "POST",
                                        "method:POST",
                                        p,
                                        cx,
                                    ))
                                    .child(self.quick_token_chip(
                                        "qt-no-opt",
                                        tr(lang, "无 OPTIONS", "!OPTIONS"),
                                        "!method:OPTIONS",
                                        p,
                                        cx,
                                    ))
                                    .child(self.quick_token_chip(
                                        "qt-no-static",
                                        tr(lang, "去静态", "No Static"),
                                        "!ext:png,jpg,jpeg,gif,webp,svg,ico,css,woff,woff2",
                                        p,
                                        cx,
                                    ))
                                    .when(self.has_active_filters(), |el| {
                                        el.child(
                                            div()
                                                .id("qt-reset-all")
                                                .h(px(22.0))
                                                .px(px(7.0))
                                                .rounded(R_PILL)
                                                .cursor_pointer()
                                                .bg(p.danger_soft)
                                                .border_1()
                                                .border_color(p.danger.opacity(0.4))
                                                .flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .text_size(FS_11)
                                                .text_color(p.danger)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.clear_all_filters(window, cx);
                                                }))
                                                .child(lucide("x").xsmall())
                                                .child(tr(lang, "重置", "Reset")),
                                        )
                                    }),
                            )
                            // Right side of filter bar: non-overlapping Auto-Scroll toggle & Diff pill
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_shrink_0()
                                    .gap(px(5.0))
                                    .when(count > 0, |el| {
                                        let on = self.auto_scroll;
                                        el.child(
                                            div()
                                                .id("btn-auto-scroll")
                                                .h(px(22.0))
                                                .px(px(7.0))
                                                .rounded(R_PILL)
                                                .cursor_pointer()
                                                .border_1()
                                                .border_color(if on {
                                                    p.stroke
                                                } else {
                                                    p.accent.opacity(0.55)
                                                })
                                                .bg(if on { p.control } else { p.row_selected })
                                                .hover(|s| s.bg(p.control_hover))
                                                .flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .text_size(FS_11)
                                                .font_weight(if on {
                                                    WEIGHT_MEDIUM
                                                } else {
                                                    WEIGHT_SEMIBOLD
                                                })
                                                .text_color(if on { p.ink_3 } else { p.accent })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if this.auto_scroll {
                                                        this.auto_scroll = false;
                                                    } else {
                                                        this.auto_scroll = true;
                                                        if !this.cached_records.is_empty() {
                                                            this.list_scroll.scroll_to_item(
                                                                this.cached_records.len() - 1,
                                                                ScrollStrategy::Bottom,
                                                            );
                                                        }
                                                    }
                                                    cx.notify();
                                                }))
                                                .child(lucide("arrow-down").xsmall())
                                                .child(if on {
                                                    tr(lang, "自动滚底", "Auto")
                                                } else {
                                                    tr(lang, "回到底部", "Latest")
                                                }),
                                        )
                                    }),
                            ),
                    )
                    // 1.2. Active Diff Comparison Bar (clean dedicated bar with unmistakable Cancel × button!)
                    .when_some(self.selected_id.zip(self.compare_id), |el, (a, b)| {
                        el.child(
                            div()
                                .px(px(10.0))
                                .py(px(5.0))
                                .bg(p.purple_soft)
                                .border_b_1()
                                .border_color(p.purple.opacity(0.4))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_size(FS_11)
                                        .text_color(p.purple)
                                        .child(lucide("git-compare").xsmall())
                                        .child(match lang {
                                            Language::ZhCn => format!("已选中对比请求：#{a} 与 #{b}（再次 Ctrl+点击或按 Esc 可取消）"),
                                            Language::EnUs => format!("Comparing #{a} vs #{b} (Ctrl+Click again or press Esc to cancel)"),
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .id("btn-open-diff")
                                                .h(px(22.0))
                                                .px(px(9.0))
                                                .rounded(R_4)
                                                .cursor_pointer()
                                                .bg(p.accent)
                                                .text_color(p.on_accent)
                                                .text_size(FS_11)
                                                .font_weight(WEIGHT_SEMIBOLD)
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.drawer = ActiveDrawer::Diff;
                                                    cx.notify();
                                                }))
                                                .child(tr(lang, "打开 Diff 对比", "Open Diff")),
                                        )
                                        .child(
                                            div()
                                                .id("btn-cancel-diff")
                                                .h(px(22.0))
                                                .px(px(8.0))
                                                .rounded(R_4)
                                                .cursor_pointer()
                                                .bg(p.control)
                                                .border_1()
                                                .border_color(p.stroke_strong)
                                                .hover(|s| s.bg(p.control_hover))
                                                .text_size(FS_11)
                                                .text_color(p.ink)
                                                .flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.clear_compare(cx);
                                                }))
                                                .child(lucide("x").xsmall())
                                                .child(tr(lang, "取消对比", "Cancel")),
                                        ),
                                ),
                        )
                    })
                    // 1.3. Active Sidebar Scope Pill Bar (1-click dismiss app/host scope right from table)
                    .when(self.selected_app.is_some() || self.selected_host.is_some(), |el| {
                        let app_opt = self.selected_app.clone();
                        let host_opt = self.selected_host.clone();
                        el.child(
                            div()
                                .px(px(10.0))
                                .py(px(4.0))
                                .bg(p.surface_raised)
                                .border_b_1()
                                .border_color(p.stroke)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(p.ink_3)
                                        .child(tr(lang, "当前范围:", "Scope:")),
                                )
                                .when_some(app_opt, |row, app| {
                                    row.child(
                                        div()
                                            .id("scope-clear-app")
                                            .px(px(7.0))
                                            .py(px(1.5))
                                            .rounded(R_PILL)
                                            .cursor_pointer()
                                            .bg(p.row_selected)
                                            .border_1()
                                            .border_color(p.accent.opacity(0.45))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .text_size(FS_11)
                                            .text_color(p.accent)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.selected_app = None;
                                                this.refresh_filtered_view(cx);
                                            }))
                                            .child(format!("{}: {app}", tr(lang, "应用", "App")))
                                            .child(lucide("x").xsmall()),
                                    )
                                })
                                .when_some(host_opt, |row, host| {
                                    row.child(
                                        div()
                                            .id("scope-clear-host")
                                            .px(px(7.0))
                                            .py(px(1.5))
                                            .rounded(R_PILL)
                                            .cursor_pointer()
                                            .bg(p.row_selected)
                                            .border_1()
                                            .border_color(p.accent.opacity(0.45))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .text_size(FS_11)
                                            .text_color(p.accent)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.selected_host = None;
                                                this.refresh_filtered_view(cx);
                                            }))
                                            .child(format!("{}: {host}", tr(lang, "域名", "Host")))
                                            .child(lucide("x").xsmall()),
                                    )
                                }),
                        )
                    })
                    // 1.5. Visual Chinese Filter Builder (expandable, zero English syntax needed)
                    .when(self.filter_builder_open, |el| {
                        el.child(self.render_filter_builder(p, cx))
                    })
                    // Port conflict banner
                    .when_some(port_conflict, |el, msg| {
                        el.child(
                            div()
                                .px(px(12.0))
                                .py(px(6.0))
                                .bg(p.warning_soft)
                                .border_b_1()
                                .border_color(p.warning.opacity(0.4))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(FS_12)
                                .text_color(p.warning)
                                .child(msg)
                                .child(
                                    div()
                                        .id("btn-dismiss-conflict")
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            *this.backend.port_conflict_msg.lock() = None;
                                            cx.notify();
                                        }))
                                        .child(lucide("x").xsmall()),
                                ),
                        )
                    })
                    // Pending LAN device approval banner
                    .when(!pending_lan.is_empty(), |el| {
                        let ip = pending_lan[0].clone();
                        let ip_ok = ip.clone();
                        el.child(
                            div()
                                .px(px(12.0))
                                .py(px(6.0))
                                .bg(p.info_soft)
                                .border_b_1()
                                .border_color(p.info.opacity(0.4))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(FS_12)
                                .text_color(p.info)
                                .child(match lang {
                                    Language::ZhCn => {
                                        format!("新的局域网设备 {ip} 请求通过 Tapline 抓包")
                                    }
                                    Language::EnUs => {
                                        format!("New LAN device {ip} wants to connect via Tapline")
                                    }
                                })
                                .child(
                                    div()
                                        .id("btn-approve-lan")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(R_4)
                                        .cursor_pointer()
                                        .bg(p.accent)
                                        .text_color(p.on_accent)
                                        .text_size(FS_11)
                                        .font_weight(WEIGHT_SEMIBOLD)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let l = this.lang();
                                            this.backend.proxy_state.approve_lan_ip(&ip_ok);
                                            this.show_toast(
                                                match l {
                                                    Language::ZhCn => {
                                                        format!("已允许局域网设备 {ip_ok}")
                                                    }
                                                    Language::EnUs => {
                                                        format!("Approved LAN device {ip_ok}")
                                                    }
                                                },
                                                false,
                                                cx,
                                            );
                                        }))
                                        .child(tr(lang, "允许接入", "Allow Device")),
                                ),
                        )
                    })
                    // 2. Inline Breakpoint Interception Banner
                    .when_some(self.cached_breakpoints.first().cloned(), |el, bp| {
                        let bp_id = bp.id;
                        let bp_headers = bp.headers.clone();
                        el.child(
                            div()
                                .p(px(10.0))
                                .bg(p.warning_soft)
                                .border_b_1()
                                .border_color(p.warning.opacity(0.5))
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
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(FS_12)
                                                .font_weight(WEIGHT_SEMIBOLD)
                                                .text_color(p.warning)
                                                .child(lucide("circle-pause").xsmall())
                                                .child(format!(
                                                    "{} [{:?}] {} — {} {}",
                                                    tr(lang, "断点命中", "Breakpoint"),
                                                    bp.phase,
                                                    bp.rule_name,
                                                    bp.method,
                                                    bp.url
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .id("bp-resume-orig")
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(R_4)
                                                        .cursor_pointer()
                                                        .bg(p.control)
                                                        .border_1()
                                                        .border_color(p.stroke_strong)
                                                        .text_size(FS_11)
                                                        .text_color(p.ink)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.backend
                                                                    .proxy_state
                                                                    .breakpoints
                                                                    .resolve(
                                                                        bp_id,
                                                                        BreakpointDecision::ResumeOriginal,
                                                                    );
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(tr(lang, "原样放行", "Resume Original")),
                                                )
                                                .child(
                                                    div()
                                                        .id("bp-apply")
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(R_4)
                                                        .cursor_pointer()
                                                        .bg(p.accent)
                                                        .text_size(FS_11)
                                                        .font_weight(WEIGHT_SEMIBOLD)
                                                        .text_color(p.on_accent)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                let st = this
                                                                    .bp_status_input
                                                                    .read(cx)
                                                                    .value()
                                                                    .trim()
                                                                    .parse::<u16>()
                                                                    .ok();
                                                                let body = this
                                                                    .bp_body_input
                                                                    .read(cx)
                                                                    .value()
                                                                    .to_string()
                                                                    .into_bytes();
                                                                this.backend
                                                                    .proxy_state
                                                                    .breakpoints
                                                                    .resolve(
                                                                        bp_id,
                                                                        BreakpointDecision::ResumeModified {
                                                                            status: st,
                                                                            headers: bp_headers.clone(),
                                                                            body,
                                                                        },
                                                                    );
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(tr(lang, "应用修改并放行", "Apply & Resume")),
                                                )
                                                .child(
                                                    div()
                                                        .id("bp-abort")
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(R_4)
                                                        .cursor_pointer()
                                                        .bg(p.danger)
                                                        .text_size(FS_11)
                                                        .font_weight(WEIGHT_SEMIBOLD)
                                                        .text_color(rgb(0xffffff))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.backend
                                                                    .proxy_state
                                                                    .breakpoints
                                                                    .resolve(
                                                                        bp_id,
                                                                        BreakpointDecision::Abort,
                                                                    );
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(tr(lang, "中止", "Abort")),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .when(bp.status.is_some(), |row| {
                                            row.child(
                                                div()
                                                    .w(px(72.0))
                                                    .child(Input::new(&self.bp_status_input).xsmall()),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .mono_text()
                                                .child(Textarea::new(&self.bp_body_input).xsmall().h(px(90.0))),
                                        ),
                                ),
                        )
                    })
                    // 3. Sticky Table Header
                    .child(
                        div()
                            .h(px(28.0))
                            .pl(px(10.0))
                            .pr(px(22.0))
                            .bg(p.surface_raised)
                            .border_b_1()
                            .border_color(p.stroke)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .text_color(p.ink_3)
                            .child(div().w(px(34.0)).child("#"))
                            .child(div().w(px(52.0)).child(tr(lang, "方法", "METHOD")))
                            .child(div().w(px(44.0)).child(tr(lang, "状态", "STATUS")))
                            .child(div().flex_1().min_w_0().child(tr(lang, "接口路径 / 域名", "PATH / HOST")))
                            .when_some(custom_col.clone(), |el, col| {
                                el.child(div().w(px(96.0)).truncate().child(col.to_uppercase()))
                            })
                            .child(div().w(px(72.0)).child(tr(lang, "应用", "APP")))
                            .child(div().w(px(40.0)).child(tr(lang, "类型", "TYPE")))
                            .child(div().w(px(54.0)).text_right().child(tr(lang, "大小", "SIZE")))
                            .child(div().w(px(60.0)).text_right().child(tr(lang, "耗时", "TIME"))),
                    )
                    // 4. Virtualized Traffic Rows + Always-Visible Draggable Scrollbar
                    .child(if count == 0 {
                        if self.cached_stats.total_in_session > 0 || self.has_active_filters() {
                            self.render_no_matches_state(p, cx).into_any_element()
                        } else {
                            self.render_empty_traffic_state(p, cx).into_any_element()
                        }
                    } else {
                        let custom_col_for_list = custom_col.clone();
                        let selected_id = self.selected_id;
                        let compare_id = self.compare_id;
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, _| {
                                if ev.delta.pixel_delta(px(20.0)).y > px(0.0) {
                                    this.auto_scroll = false;
                                }
                            }))
                            .child(
                                uniform_list(
                                    "tapline-traffic-list",
                                    count,
                                    cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                                        let l = this.lang();
                                        let cfg_guard = this.backend.proxy_state.config.read();
                                        let rules_snapshot = &cfg_guard.rules;
                                        range
                                            .map(|ix| {
                                                let rec = &this.cached_records[ix];
                                                let is_bypassed =
                                                    rules_snapshot.should_bypass_ssl(&rec.request.host);
                                                render_traffic_row(
                                                    ix,
                                                    rec,
                                                    selected_id == Some(rec.id),
                                                    compare_id == Some(rec.id),
                                                    is_bypassed,
                                                    custom_col_for_list.as_deref(),
                                                    l,
                                                    p,
                                                    cx,
                                                )
                                            })
                                            .collect()
                                    }),
                                )
                                .flex_1()
                                .min_h_0()
                                .track_scroll(&self.list_scroll),
                            )
                            .child(
                                Scrollbar::vertical(&self.list_scroll)
                                    .id("tapline-traffic-scrollbar")
                                    .mode(ScrollbarMode::Always)
                                    .styles(move |s| {
                                        s.track(|t| {
                                            t.bg(p.surface_raised.opacity(0.45))
                                                .border_color(p.stroke.opacity(0.5))
                                                .width(px(12.0))
                                        })
                                        .thumb(|th| {
                                            th.bg(p.ink_3.opacity(0.6))
                                                .width(px(6.0))
                                                .radius(px(3.0))
                                                .inset(px(3.0))
                                                .min_length(px(36.0))
                                        })
                                        .thumb_hover(|th| {
                                            th.bg(p.ink_2.opacity(0.85))
                                                .width(px(8.0))
                                                .radius(px(4.0))
                                                .inset(px(2.0))
                                        })
                                        .thumb_active(|th| {
                                            th.bg(p.accent)
                                                .width(px(8.0))
                                                .radius(px(4.0))
                                                .inset(px(2.0))
                                        })
                                    }),
                            )
                            .into_any_element()
                    }),
            )
    }

    fn quick_token_chip(
        &self,
        id: &'static str,
        label: &'static str,
        token: &'static str,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.has_filter_token(token);
        div()
            .id(id)
            .h(px(22.0))
            .px(px(7.0))
            .rounded(R_PILL)
            .cursor_pointer()
            .border_1()
            .border_color(if active {
                p.accent.opacity(0.5)
            } else {
                p.stroke
            })
            .bg(if active { p.row_selected } else { p.control })
            .hover(|s| s.bg(p.control_hover))
            .flex()
            .items_center()
            .text_size(FS_11)
            .font_weight(if active { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
            .text_color(if active { p.accent } else { p.ink_2 })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toggle_filter_token(token, window, cx);
            }))
            .child(label)
    }

    fn render_filter_builder(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let fields: [(&'static str, &'static str, &'static str); 9] = [
            ("host", tr(lang, "域名", "Domain"), "api.example.com"),
            ("method", tr(lang, "请求方法", "Method"), "GET / POST / OPTIONS"),
            ("status", tr(lang, "状态码", "Status"), "500 / 4xx / 200"),
            ("app", tr(lang, "应用名", "App"), "chrome / node / curl"),
            ("type", tr(lang, "响应类型", "Type"), "json / html / sse / ws"),
            ("ext", tr(lang, "文件后缀", "Extension"), "png,jpg,css,js"),
            ("body", tr(lang, "正文包含", "Body"), "token / error"),
            ("header", tr(lang, "请求/响应头", "Header"), "Authorization"),
            ("duration", tr(lang, "耗时", "Duration"), ">500ms / >1s"),
        ];
        let cur_idx = self.filter_field_idx.min(fields.len() - 1);
        let (field_key, _, field_hint) = fields[cur_idx];
        let neg = self.filter_negated;

        let presets: Vec<(&'static str, &'static str)> = match field_key {
            "method" => vec![
                ("GET", "GET"),
                ("POST", "POST"),
                ("PUT", "PUT"),
                ("DELETE", "DELETE"),
                ("OPTIONS", "OPTIONS"),
            ],
            "status" => vec![
                ("2xx 成功", "2xx"),
                ("3xx 重定向", "3xx"),
                ("4xx 客户端错", "4xx"),
                ("5xx 服务端错", "5xx"),
                ("401", "401"),
                ("403", "403"),
                ("404", "404"),
                ("500", "500"),
            ],
            "type" => vec![
                ("JSON", "json"),
                ("HTML", "html"),
                ("SSE / AI", "sse"),
                ("WebSocket", "ws"),
                ("错误", "error"),
            ],
            "ext" => vec![
                ("图片 (png/jpg/svg)", "png,jpg,jpeg,gif,webp,svg,ico"),
                ("样式/字体 (css/woff)", "css,woff,woff2,ttf"),
                ("脚本 (js/map)", "js,mjs,map"),
            ],
            "duration" => vec![
                ("> 200ms", ">200ms"),
                ("> 500ms", ">500ms"),
                ("> 1s", ">1s"),
                ("> 3s", ">3s"),
            ],
            _ => vec![],
        };

        div()
            .px(px(10.0))
            .py(px(8.0))
            .bg(p.surface_raised)
            .border_b_1()
            .border_color(p.stroke)
            .flex()
            .flex_col()
            .gap(px(7.0))
            // Row 1: Field selector + Close
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(FS_11)
                                    .text_color(p.ink_3)
                                    .mr(px(2.0))
                                    .child(tr(lang, "按字段筛选:", "Field:")),
                            )
                            .children(fields.iter().enumerate().map(|(ix, (k, label, _))| {
                                let active = ix == cur_idx;
                                div()
                                    .id(("fb-field", ix))
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(if active { p.row_selected } else { p.control })
                                    .border_1()
                                    .border_color(if active { p.accent.opacity(0.45) } else { p.stroke })
                                    .text_size(FS_11)
                                    .text_color(if active { p.accent } else { p.ink_2 })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.filter_field_idx = ix;
                                        cx.notify();
                                    }))
                                    .child(format!("{label} ({k})"))
                            })),
                    )
                    .child(
                        div()
                            .id("fb-close")
                            .p(px(3.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.control_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.filter_builder_open = false;
                                cx.notify();
                            }))
                            .child(lucide("x").xsmall().text_color(p.ink_3)),
                    ),
            )
            // Row 2: Include/Exclude toggle + Value input + Add button
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("fb-neg-toggle")
                            .h(px(26.0))
                            .px(px(9.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .bg(if neg { p.danger_soft } else { p.success_soft })
                            .border_1()
                            .border_color(if neg { p.danger.opacity(0.45) } else { p.success.opacity(0.45) })
                            .flex()
                            .items_center()
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .text_color(if neg { p.danger } else { p.success })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.filter_negated = !this.filter_negated;
                                cx.notify();
                            }))
                            .child(if neg {
                                tr(lang, "排除 (!)", "Exclude (!)")
                            } else {
                                tr(lang, "包含 (匹配)", "Include")
                            }),
                    )
                    .child(div().flex_1().child(Input::new(&self.filter_val_input).xsmall()))
                    .child(
                        div()
                            .id("fb-add-btn")
                            .h(px(26.0))
                            .px(px(10.0))
                            .rounded(R_4)
                            .cursor_pointer()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let raw_val = this.filter_val_input.read(cx).value().trim().to_string();
                                if raw_val.is_empty() {
                                    return;
                                }
                                let val = if raw_val.contains(' ') && !raw_val.starts_with('"') {
                                    format!("\"{raw_val}\"")
                                } else {
                                    raw_val
                                };
                                let prefix = if this.filter_negated { "!" } else { "" };
                                let token = format!("{prefix}{field_key}:{val}");
                                this.append_filter_token(&token, window, cx);
                                this.filter_val_input
                                    .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                            }))
                            .child(lucide("plus").xsmall())
                            .child(tr(lang, "添加条件", "Add")),
                    ),
            )
            // Row 3: Quick clickable presets for the chosen field (or hint)
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(p.ink_3)
                            .child(if presets.is_empty() {
                                match lang {
                                    Language::ZhCn => format!("示例输入：{field_hint}（也支持直接在顶部搜索框输入任意关键词）"),
                                    Language::EnUs => format!("Example: {field_hint} (or type any keyword directly in the search bar)"),
                                }
                            } else {
                                tr(lang, "快捷点选:", "Quick pick:").to_string()
                            }),
                    )
                    .children(presets.into_iter().enumerate().map(|(ix, (label, val))| {
                        div()
                            .id(("fb-preset", ix))
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(R_PILL)
                            .cursor_pointer()
                            .bg(p.control)
                            .border_1()
                            .border_color(p.stroke)
                            .hover(|s| s.bg(p.control_hover))
                            .text_size(px(10.5))
                            .text_color(p.ink_2)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let prefix = if this.filter_negated { "!" } else { "" };
                                let token = format!("{prefix}{field_key}:{val}");
                                this.toggle_filter_token(&token, window, cx);
                            }))
                            .child(if neg { format!("! {label}") } else { label.to_string() })
                    })),
            )
    }

    fn render_no_matches_state(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let total = self.cached_stats.total_in_session;
        let mut active_labels: Vec<String> = Vec::new();
        if !self.filter_query.raw.trim().is_empty() {
            active_labels.push(format!(
                "{}: {}",
                tr(lang, "搜索", "Query"),
                self.filter_query.raw.trim()
            ));
        }
        if self.quick_filter != QuickFilter::All {
            active_labels.push(format!(
                "{}: {}",
                tr(lang, "分类", "Type"),
                quick_filter_label(lang, self.quick_filter)
            ));
        }
        if let Some(app) = &self.selected_app {
            active_labels.push(format!("{}: {app}", tr(lang, "应用", "App")));
        }
        if let Some(host) = &self.selected_host {
            active_labels.push(format!("{}: {host}", tr(lang, "域名", "Host")));
        }
        if self.sidebar_mode == crate::app::SidebarMode::Starred {
            active_labels.push(tr(lang, "仅看星标", "Starred only").to_string());
        }

        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .p(px(24.0))
            .child(
                div()
                    .size(px(44.0))
                    .rounded(px(12.0))
                    .bg(p.control)
                    .border_1()
                    .border_color(p.stroke_strong)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(lucide("search").text_color(p.ink_3)),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(WEIGHT_SEMIBOLD)
                    .text_color(p.ink)
                    .child(tr(lang, "未找到匹配的请求", "No matching requests")),
            )
            .child(
                div()
                    .max_w(px(440.0))
                    .text_center()
                    .text_size(FS_12)
                    .text_color(p.ink_2)
                    .child(match lang {
                        Language::ZhCn => {
                            if total > 0 {
                                format!("当前会话已捕获 {total} 条流量，但没有请求同时满足以下筛选条件：")
                            } else {
                                "当前已启用筛选条件，暂未捕获到匹配的请求：".to_string()
                            }
                        }
                        Language::EnUs => {
                            if total > 0 {
                                format!("{total} requests captured in this session, but none match the active filters:")
                            } else {
                                "No requests match the active filters yet:".to_string()
                            }
                        }
                    }),
            )
            .when(!active_labels.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(6.0))
                        .children(active_labels.into_iter().map(|lbl| {
                            div()
                                .px(px(9.0))
                                .py(px(3.0))
                                .rounded(R_PILL)
                                .bg(p.surface_raised)
                                .border_1()
                                .border_color(p.stroke_strong)
                                .mono_text()
                                .text_size(FS_11)
                                .text_color(p.ink_2)
                                .child(lbl)
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("nomatch-clear-btn")
                            .h(px(30.0))
                            .px(px(14.0))
                            .rounded(p.control_radius)
                            .cursor_pointer()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(FS_12)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.clear_all_filters(window, cx);
                            }))
                            .child(lucide("x").xsmall())
                            .child(tr(lang, "清除全部筛选", "Clear All Filters")),
                    )
                    .child(
                        div()
                            .id("nomatch-open-builder")
                            .h(px(30.0))
                            .px(px(12.0))
                            .rounded(p.control_radius)
                            .cursor_pointer()
                            .bg(p.control)
                            .border_1()
                            .border_color(p.stroke_strong)
                            .text_size(FS_12)
                            .text_color(p.ink)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.filter_builder_open = true;
                                cx.notify();
                            }))
                            .child(lucide("sliders-horizontal").xsmall())
                            .child(tr(lang, "调整筛选条件", "Edit Filters")),
                    ),
            )
    }

    fn render_empty_traffic_state(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let port = self.backend.current_port();
        let sys_on = self.backend.is_system_proxy_active();
        let cert_ok = *self.backend.cert_installed.lock();
        let low_integrity = self.backend.low_integrity;

        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .p(px(24.0))
            .when(low_integrity, |el| {
                el.child(
                    div()
                        .w(px(500.0))
                        .max_w_full()
                        .px(px(12.0))
                        .py(px(9.0))
                        .rounded(p.control_radius)
                        .bg(p.warning_soft)
                        .border_1()
                        .border_color(p.warning.opacity(0.45))
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .child(div().pt(px(2.0)).flex_shrink_0().child(lucide("triangle-alert").small().text_color(p.warning)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(FS_11)
                                .text_color(p.ink)
                                .child(tr(
                                    lang,
                                    "检测到当前处于 Windows 低完整性模式（所在目录继承了沙箱 Low 标签）：系统会拦截「系统代理」与「安装证书」。请将 tapline.exe 复制（勿剪切）到普通目录运行，或在设置中点击「管理员安装 / 打开证书文件」。",
                                    "Running at Windows Low Integrity (inherited from a sandboxed folder): Windows blocks System Proxy & CA writes. Copy (do not move) tapline.exe to a normal folder, or use Admin Install / Open .cer in Settings.",
                                )),
                        ),
                )
            })
            .child(
                div()
                    .size(px(46.0))
                    .rounded(px(12.0))
                    .bg(p.info_soft)
                    .border_1()
                    .border_color(p.accent.opacity(0.3))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(lucide("activity").text_color(p.accent)),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(WEIGHT_SEMIBOLD)
                    .text_color(p.ink)
                    .child(tr(lang, "等待 HTTP / HTTPS 流量接入", "Waiting for HTTP / HTTPS traffic")),
            )
            .child(
                div()
                    .max_w(px(420.0))
                    .text_center()
                    .text_size(FS_12)
                    .text_color(p.ink_2)
                    .child(match lang {
                        Language::ZhCn => format!(
                            "代理已监听在 127.0.0.1:{port}。点击顶栏开启「系统代理」接管浏览器流量，或点击下方启动「代理终端」调试 curl / Go / Node / Python。"
                        ),
                        Language::EnUs => format!(
                            "Proxy listening on 127.0.0.1:{port}. Enable System Proxy in the top bar or launch a Proxy Terminal for curl / Go / Node / Python."
                        ),
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(!sys_on, |el| {
                        el.child(
                            div()
                                .id("empty-enable-proxy")
                                .h(px(30.0))
                                .px(px(12.0))
                                .rounded(p.control_radius)
                                .cursor_pointer()
                                .bg(p.accent)
                                .text_color(p.on_accent)
                                .text_size(FS_12)
                                .font_weight(WEIGHT_SEMIBOLD)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let l = this.lang();
                                    match this.backend.toggle_system_proxy() {
                                        Ok(_) => this.show_toast(
                                            tr(l, "系统代理已开启", "System proxy enabled"),
                                            false,
                                            cx,
                                        ),
                                        Err(e) => this.show_toast(format!("{e}"), true, cx),
                                    }
                                }))
                                .child(lucide("radio").xsmall())
                                .child(tr(lang, "开启系统代理", "Enable System Proxy")),
                        )
                    })
                    .when(!cert_ok, |el| {
                        el.child(
                            div()
                                .id("empty-install-ca")
                                .h(px(30.0))
                                .px(px(12.0))
                                .rounded(p.control_radius)
                                .cursor_pointer()
                                .bg(p.control)
                                .border_1()
                                .border_color(p.stroke_strong)
                                .text_color(p.ink)
                                .text_size(FS_12)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .hover(|s| s.bg(p.control_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let l = this.lang();
                                    match this.backend.install_cert() {
                                        Ok(()) => this.show_toast(
                                            tr(l, "根证书已安装至 CurrentUser\\ROOT", "Root CA installed to CurrentUser\\ROOT"),
                                            false,
                                            cx,
                                        ),
                                        Err(e) => this.show_toast(format!("{e}"), true, cx),
                                    }
                                }))
                                .child(lucide("shield-check").xsmall().text_color(p.warning))
                                .child(tr(lang, "安装 HTTPS 证书", "Install HTTPS CA")),
                        )
                    })
                    .child(
                        div()
                            .id("empty-open-term")
                            .h(px(30.0))
                            .px(px(12.0))
                            .rounded(p.control_radius)
                            .cursor_pointer()
                            .bg(p.control)
                            .border_1()
                            .border_color(p.stroke_strong)
                            .text_color(p.ink)
                            .text_size(FS_12)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .hover(|s| s.bg(p.control_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let l = this.lang();
                                let _ = this.backend.launch_terminal();
                                this.show_toast(
                                    tr(l, "代理终端已启动", "Proxy terminal launched"),
                                    false,
                                    cx,
                                );
                            }))
                            .child(lucide("terminal").xsmall())
                            .child(tr(lang, "代理终端", "Proxy Terminal")),
                    ),
            )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_traffic_row(
    ix: usize,
    rec: &tapline_core::TrafficRecord,
    selected: bool,
    is_compare: bool,
    is_bypassed: bool,
    custom_col: Option<&str>,
    lang: Language,
    p: Palette,
    cx: &mut Context<TaplineApp>,
) -> AnyElement {
    let rec_id = rec.id;
    let is_failed = rec.failure.is_some() || rec.state == RecordState::Failed;
    let (m_fg, m_bg) = p.method_colors(&rec.request.method);
    let (s_fg, s_bg) = p.status_colors(rec.status_code(), is_failed);

    let status_text = if is_failed {
        "ERR".to_string()
    } else if rec.state == RecordState::Paused {
        "BP".to_string()
    } else if let Some(code) = rec.status_code() {
        code.to_string()
    } else {
        "...".to_string()
    };

    let row_tint = match rec.color {
        RowColor::Red => Some(p.danger_soft.opacity(0.6)),
        RowColor::Amber => Some(p.warning_soft.opacity(0.6)),
        RowColor::Green => Some(p.success_soft.opacity(0.6)),
        RowColor::Blue => Some(p.info_soft.opacity(0.6)),
        RowColor::Purple => Some(p.purple_soft.opacity(0.6)),
        RowColor::None => None,
    };

    let base_bg = if selected {
        p.row_selected
    } else if is_compare {
        p.purple_soft
    } else if let Some(tint) = row_tint {
        tint
    } else if p.show_zebra && ix % 2 == 1 {
        p.row_alt
    } else {
        gpui_kit::transparent_black()
    };

    let dur_ms = rec.timing.total_ms.unwrap_or(0.0);
    let dur_label = if rec.state == RecordState::Streaming {
        tr(lang, "流式", "live").to_string()
    } else if rec.state == RecordState::Pending {
        "...".to_string()
    } else if dur_ms >= 1000.0 {
        format!("{:.2}s", dur_ms / 1000.0)
    } else if dur_ms > 0.0 {
        format!("{:.0}ms", dur_ms)
    } else {
        "-".to_string()
    };
    let bar_ratio = (dur_ms / 1500.0).clamp(0.04, 1.0) as f32;
    let bar_color = if dur_ms >= 1000.0 {
        p.warning
    } else if is_failed {
        p.danger
    } else {
        p.accent.opacity(0.75)
    };

    let bypass_host = rec
        .failure
        .as_ref()
        .filter(|f| f.kind.suggests_ssl_bypass())
        .map(|_| rec.request.host.clone());

    div()
        .id(("trow", rec_id))
        .h(p.row_height)
        .w_full()
        .pl(px(10.0))
        .pr(px(22.0))
        .relative()
        .cursor_pointer()
        .bg(base_bg)
        .hover(move |s| s.bg(if selected { p.row_selected } else { p.row_hover }))
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(p.mono_fs)
        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
            let is_ctrl = ev.modifiers().control;
            this.select_record(rec_id, is_ctrl, window, cx);
        }))
        .when(selected || is_compare, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(4.0))
                    .bottom(px(4.0))
                    .w(px(3.0))
                    .rounded(px(2.0))
                    .bg(if selected { p.accent } else { p.purple }),
            )
        })
        .child(
            div()
                .w(px(34.0))
                .mono_text()
                .text_size(FS_11)
                .text_color(p.ink_3)
                .flex()
                .items_center()
                .gap(px(3.0))
                .when(rec.starred, |el| {
                    el.child(lucide("star").xsmall().text_color(p.warning))
                })
                .child(rec.id.to_string()),
        )
        .child(
            div().w(px(52.0)).flex().items_center().child(
                div()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(R_4)
                    .bg(m_bg)
                    .mono_text()
                    .text_size(FS_11)
                    .font_weight(WEIGHT_SEMIBOLD)
                    .text_color(m_fg)
                    .child(rec.request.method.clone()),
            ),
        )
        .child(
            div().w(px(44.0)).flex().items_center().child(
                div()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(R_4)
                    .bg(s_bg)
                    .mono_text()
                    .text_size(FS_11)
                    .font_weight(WEIGHT_SEMIBOLD)
                    .text_color(s_fg)
                    .child(status_text),
            ),
        )
        .child({
            let is_default_port = (rec.request.scheme == "https" && rec.request.port == 443)
                || (rec.request.scheme == "http" && rec.request.port == 80);
            let host_label = if is_default_port {
                rec.request.host.clone()
            } else {
                format!("{}:{}", rec.request.host, rec.request.port)
            };
            let primary_path = if let Some(fail) = &rec.failure {
                format!("{} — {}", rec.request.host, fail.kind.label())
            } else if rec.request.path_and_query.is_empty() {
                "/".to_string()
            } else {
                rec.request.path_and_query.clone()
            };

            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(1.0))
                // Line 1: Route path & query (gets 100% width regardless of domain length!)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .mono_text()
                        .text_size(p.mono_fs)
                        .font_weight(WEIGHT_MEDIUM)
                        .text_color(if is_failed { p.danger } else { p.ink })
                        .child(primary_path),
                )
                // Line 2: Host + rule hit / note / SSL bypass chips
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .mono_text()
                                .text_size(px(10.5))
                                .text_color(p.ink_3)
                                .child(host_label),
                        )
                        .when(!rec.rule_hits.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .rounded(R_4)
                                    .bg(p.purple_soft)
                                    .text_size(px(9.5))
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.purple)
                                    .child(rec.rule_hits[0].kind.clone()),
                            )
                        })
                        .when(!rec.note.is_empty(), |el| {
                            el.child(lucide("sticky-note").xsmall().text_color(p.warning))
                        })
                        .when_some(bypass_host, |el, host_for_bypass| {
                            if is_bypassed {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(5.0))
                                        .rounded(R_4)
                                        .bg(p.success_soft)
                                        .border_1()
                                        .border_color(p.success.opacity(0.4))
                                        .text_color(p.success)
                                        .text_size(px(9.5))
                                        .font_weight(WEIGHT_SEMIBOLD)
                                        .child(tr(lang, "✓ 已透传", "✓ Bypassed")),
                                )
                            } else {
                                el.child(
                                    div()
                                        .id(("row-bypass", rec_id))
                                        .flex_shrink_0()
                                        .px(px(5.0))
                                        .rounded(R_4)
                                        .cursor_pointer()
                                        .bg(p.danger)
                                        .text_color(rgb(0xffffff))
                                        .text_size(px(9.5))
                                        .font_weight(WEIGHT_SEMIBOLD)
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.add_host_to_ssl_bypass(&host_for_bypass, cx);
                                        }))
                                        .child(tr(lang, "放行 SSL", "Bypass SSL")),
                                )
                            }
                        }),
                )
        })
        .when_some(custom_col, |el, col_name| {
            let val = rec.header_value(col_name).unwrap_or("-").to_string();
            el.child(
                div()
                    .w(px(96.0))
                    .truncate()
                    .mono_text()
                    .text_size(FS_11)
                    .text_color(p.ink_2)
                    .child(val),
            )
        })
        .child(
            div()
                .w(px(72.0))
                .truncate()
                .text_size(FS_11)
                .text_color(p.ink_2)
                .child(rec.app_label().to_string()),
        )
        .child(
            div()
                .w(px(40.0))
                .mono_text()
                .text_size(FS_11)
                .text_color(p.ink_3)
                .child(rec.display_type()),
        )
        .child(
            div()
                .w(px(54.0))
                .text_right()
                .mono_text()
                .text_size(FS_11)
                .text_color(p.ink_2)
                .child(if rec.total_response_bytes() > 0 {
                    format_bytes(rec.total_response_bytes())
                } else {
                    "-".into()
                }),
        )
        .child(
            div()
                .w(px(60.0))
                .flex()
                .flex_col()
                .items_end()
                .justify_center()
                .gap(px(2.0))
                .child(
                    div()
                        .mono_text()
                        .text_size(FS_11)
                        .text_color(if dur_ms >= 1000.0 { p.warning } else { p.ink_2 })
                        .child(dur_label),
                )
                .when(p.show_latency_bar && dur_ms > 0.0, |el| {
                    el.child(
                        div()
                            .w(px(48.0))
                            .h(px(2.0))
                            .rounded(px(1.0))
                            .bg(p.stroke)
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(bar_ratio))
                                    .rounded(px(1.0))
                                    .bg(bar_color),
                            ),
                    )
                }),
        )
        .into_any_element()
}
