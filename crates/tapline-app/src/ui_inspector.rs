use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tapline_core::body::{decode_body, format_bytes};
use tapline_core::codec::{find_jwt_in_headers, format_hex_dump, to_curl, url_decode};
use tapline_core::{
    BodyKind, FailureKind, Language, Protocol, RowColor, TrafficRecord, WsDirection,
    assemble_llm_stream,
};

use crate::app::{ActiveDrawer, BodyViewMode, InspectorSide, InspectorTab, MainPage, TaplineApp};
use crate::assets::lucide;
use crate::i18n::tr;
use crate::theme::{
    FS_11, FS_12, FS_13, Palette, R_4, TaplineFont, WEIGHT_MEDIUM, WEIGHT_SEMIBOLD,
};

impl TaplineApp {
    pub(crate) fn render_inspector_card(
        &self,
        p: Palette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let Some(rec) = self.selected_record().cloned() else {
            return div()
                .size_full()
                .pl(px(3.0))
                .child(
                    div()
                        .size_full()
                        .rounded(p.card_radius)
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.stroke)
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .child(lucide("inspector").text_color(p.ink_3))
                        .child(
                            div()
                                .text_size(FS_13)
                                .text_color(p.ink_2)
                                .child(tr(lang, "选择一条请求以查看详情", "Select a request to inspect")),
                        )
                        .child(
                            div()
                                .text_size(FS_11)
                                .text_color(p.ink_3)
                                .child(tr(
                                    lang,
                                    "提示：按住 Ctrl 点击第二条请求可一键对比 Diff",
                                    "Tip: Ctrl+Click a second request to compare Diff",
                                )),
                        ),
                )
                .into_any_element();
        };

        let is_failed = rec.failure.is_some();
        let (m_fg, m_bg) = p.method_colors(&rec.request.method);
        let (s_fg, s_bg) = p.status_colors(rec.status_code(), is_failed);
        let rec_repeat = rec.clone();
        let rec_edit = rec.clone();
        let rec_curl = rec.clone();
        let rec_mock = rec.clone();
        let rec_remote = rec.clone();
        let rec_rewrite = rec.clone();
        let rec_bp = rec.clone();
        let rec_block = rec.clone();
        let has_pct_encoding = rec.request.url.contains('%');
        let display_url = if self.url_decoded {
            url_decode(&rec.request.url).unwrap_or_else(|_| rec.request.url.clone())
        } else {
            rec.request.url.clone()
        };
        let url_char_len = display_url.chars().count();
        let is_long_url = url_char_len > 125;
        let collapsed_preview: String = if is_long_url {
            let head: String = display_url.chars().take(120).collect();
            format!("{head}…")
        } else {
            display_url.clone()
        };
        let query_params: Vec<(String, String)> = url::Url::parse(&rec.request.url)
            .map(|u| {
                u.query_pairs()
                    .map(|(k, v)| {
                        let k_str = k.into_owned();
                        let v_str = v.into_owned();
                        // Decode one extra pass if value still contains percent-encoded UTF-8
                        let v_disp = if self.url_decoded && v_str.contains('%') {
                            url_decode(&v_str).unwrap_or(v_str)
                        } else {
                            v_str
                        };
                        (k_str, v_disp)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let query_count = query_params.len();
        let url_copy = display_url.clone();
        let rec_id = rec.id;

        div()
            .size_full()
            .pl(px(3.0))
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
                    // 1. Header Summary + Full Wrapping URL + Quick Action Strip
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(9.0))
                            .border_b_1()
                            .border_color(p.stroke)
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            // Row 1: Method + Status + Protocol + App + Copy URL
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
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(R_4)
                                                    .bg(m_bg)
                                                    .mono_text()
                                                    .text_size(FS_11)
                                                    .font_weight(WEIGHT_SEMIBOLD)
                                                    .text_color(m_fg)
                                                    .child(rec.request.method.clone()),
                                            )
                                            .when_some(rec.status_code(), |el, code| {
                                                el.child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(2.0))
                                                        .rounded(R_4)
                                                        .bg(s_bg)
                                                        .mono_text()
                                                        .text_size(FS_11)
                                                        .font_weight(WEIGHT_SEMIBOLD)
                                                        .text_color(s_fg)
                                                        .child(format!("{code}")),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(R_4)
                                                    .bg(p.control)
                                                    .mono_text()
                                                    .text_size(px(10.0))
                                                    .text_color(p.ink_3)
                                                    .child(rec.request.http_version.clone()),
                                            )
                                            .when(rec.timing.via_upstream, |el| {
                                                el.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(R_4)
                                                        .bg(p.control)
                                                        .text_size(px(10.0))
                                                        .text_color(p.ink_3)
                                                        .child(tr(lang, "经上游代理", "via Upstream")),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .text_size(FS_11)
                                                    .text_color(p.ink_3)
                                                    .child(rec.app_label().to_string()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .when(has_pct_encoding, |el| {
                                                let dec_on = self.url_decoded;
                                                el.child(
                                                    div()
                                                        .id("act-url-decode")
                                                        .h(px(24.0))
                                                        .px(px(7.0))
                                                        .rounded(R_4)
                                                        .cursor_pointer()
                                                        .bg(if dec_on { p.row_selected } else { p.control })
                                                        .border_1()
                                                        .border_color(if dec_on { p.accent.opacity(0.5) } else { p.stroke })
                                                        .hover(|s| s.bg(p.control_hover))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.0))
                                                        .text_size(FS_11)
                                                        .text_color(if dec_on { p.accent } else { p.ink_2 })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.url_decoded = !this.url_decoded;
                                                            cx.notify();
                                                        }))
                                                        .child(lucide("languages").xsmall())
                                                        .child(if dec_on {
                                                            tr(lang, "已解码", "Decoded")
                                                        } else {
                                                            tr(lang, "URL 解码", "Decode")
                                                        }),
                                                )
                                            })
                                            .when(query_count > 0, |el| {
                                                let open = self.url_params_open;
                                                el.child(
                                                    div()
                                                        .id("act-url-params")
                                                        .h(px(24.0))
                                                        .px(px(7.0))
                                                        .rounded(R_4)
                                                        .cursor_pointer()
                                                        .bg(if open { p.row_selected } else { p.control })
                                                        .border_1()
                                                        .border_color(if open { p.accent.opacity(0.5) } else { p.stroke })
                                                        .hover(|s| s.bg(p.control_hover))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.0))
                                                        .text_size(FS_11)
                                                        .text_color(if open { p.accent } else { p.ink_2 })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.url_params_open = !this.url_params_open;
                                                            cx.notify();
                                                        }))
                                                        .child(format!("{} ({query_count})", tr(lang, "参数", "Params"))),
                                                )
                                            })
                                            .when(is_long_url, |el| {
                                                let exp = self.url_expanded;
                                                el.child(
                                                    div()
                                                        .id("act-url-expand")
                                                        .h(px(24.0))
                                                        .px(px(7.0))
                                                        .rounded(R_4)
                                                        .cursor_pointer()
                                                        .bg(p.control)
                                                        .border_1()
                                                        .border_color(p.stroke)
                                                        .hover(|s| s.bg(p.control_hover))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(3.0))
                                                        .text_size(FS_11)
                                                        .text_color(p.ink_2)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.url_expanded = !this.url_expanded;
                                                            cx.notify();
                                                        }))
                                                        .child(if exp {
                                                            tr(lang, "收起", "Collapse")
                                                        } else {
                                                            tr(lang, "展开", "Expand")
                                                        }),
                                                )
                                            })
                                            .child(action_pill(
                                                "act-copy-url",
                                                "copy",
                                                tr(lang, "复制", "Copy"),
                                                p,
                                                cx.listener(move |this, _, _, cx| {
                                                    let l = this.lang();
                                                    cx.write_to_clipboard(ClipboardItem::new_string(url_copy.clone()));
                                                    this.show_toast(
                                                        if this.url_decoded {
                                                            tr(l, "已复制解码后的 URL", "Copied decoded URL")
                                                        } else {
                                                            tr(l, "已复制完整 URL", "Copied full URL")
                                                        },
                                                        false,
                                                        cx,
                                                    );
                                                }),
                                            ))
                                            .child(
                                                div()
                                                    .id("btn-close-inspector")
                                                    .size(px(24.0))
                                                    .rounded(R_4)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(p.control_hover))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.close_inspector(cx);
                                                    }))
                                                    .child(lucide("x").xsmall().text_color(p.ink_2)),
                                            ),
                                    ),
                            )
                            // Row 2: Smart Collapsible URL Bar (collapsed by default if long, expands on click, supports URL Decode!)
                            .child(
                                div()
                                    .id("insp-url-box")
                                    .w_full()
                                    .max_h(px(150.0))
                                    .overflow_y_scroll()
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(R_4)
                                    .bg(p.surface_raised)
                                    .border_1()
                                    .border_color(if self.url_decoded {
                                        p.accent.opacity(0.4)
                                    } else {
                                        p.stroke
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .mono_text()
                                            .text_size(p.mono_fs)
                                            .text_color(p.ink)
                                            .child(if !is_long_url || self.url_expanded {
                                                display_url
                                            } else {
                                                collapsed_preview
                                            }),
                                    )
                                    .when(is_long_url && !self.url_expanded, |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .text_color(p.ink_3)
                                                        .child(match lang {
                                                            Language::ZhCn => format!("URL 较长（共 {url_char_len} 字符），已默认折叠"),
                                                            Language::EnUs => format!("Long URL ({url_char_len} chars), collapsed"),
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .id("url-inline-expand")
                                                        .cursor_pointer()
                                                        .text_size(px(11.0))
                                                        .font_weight(WEIGHT_MEDIUM)
                                                        .text_color(p.accent)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.url_expanded = true;
                                                            cx.notify();
                                                        }))
                                                        .child(tr(lang, "展开完整 URL ▾", "Expand full URL ▾")),
                                                ),
                                        )
                                    }),
                            )
                            // Row 2.5: Decoded Query Parameters Mini-Table (when toggled open)
                            .when(self.url_params_open && !query_params.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id("insp-query-params")
                                        .w_full()
                                        .max_h(px(180.0))
                                        .overflow_y_scroll()
                                        .rounded(R_4)
                                        .bg(p.surface_raised)
                                        .border_1()
                                        .border_color(p.stroke)
                                        .p(px(6.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .px(px(4.0))
                                                .pb(px(3.0))
                                                .border_b_1()
                                                .border_color(p.stroke)
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .font_weight(WEIGHT_SEMIBOLD)
                                                        .text_color(p.ink_3)
                                                        .child(format!(
                                                            "{} ({query_count})",
                                                            tr(lang, "Query 参数（已自动解码，点击任意行可复制值）", "Query Params (auto-decoded, click row to copy value)")
                                                        )),
                                                ),
                                        )
                                        .children(query_params.into_iter().enumerate().map(|(ix, (k, v))| {
                                            let v_copy = v.clone();
                                            div()
                                                .id(("qp-row", ix))
                                                .px(px(4.0))
                                                .py(px(2.5))
                                                .rounded(px(3.0))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(p.row_hover))
                                                .flex()
                                                .items_start()
                                                .gap(px(8.0))
                                                .mono_text()
                                                .text_size(FS_11)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let l = this.lang();
                                                    cx.write_to_clipboard(ClipboardItem::new_string(v_copy.clone()));
                                                    this.show_toast(tr(l, "已复制参数值", "Copied param value"), false, cx);
                                                }))
                                                .child(
                                                    div()
                                                        .w(px(110.0))
                                                        .flex_shrink_0()
                                                        .truncate()
                                                        .font_weight(WEIGHT_MEDIUM)
                                                        .text_color(p.syn_key)
                                                        .child(k),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_color(p.ink)
                                                        .child(v),
                                                )
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .child(action_pill(
                                        "act-repeat",
                                        "refresh-cw",
                                        tr(lang, "重放", "Repeat"),
                                        p,
                                        cx.listener(move |this, _, _, cx| {
                                            this.repeat_record(&rec_repeat, cx);
                                        }),
                                    ))
                                    .child(action_pill(
                                        "act-edit-replay",
                                        "pencil",
                                        tr(lang, "编辑", "Edit"),
                                        p,
                                        cx.listener(move |this, _, window, cx| {
                                            this.open_edit_replay(&rec_edit, window, cx);
                                        }),
                                    ))
                                    .child(action_pill(
                                        "act-curl",
                                        "copy",
                                        "cURL",
                                        p,
                                        cx.listener(move |this, _, _, cx| {
                                            let l = this.lang();
                                            let body_str = this
                                                .backend
                                                .proxy_state
                                                .store
                                                .bodies
                                                .load(&rec_curl.request.body)
                                                .ok()
                                                .and_then(|b| {
                                                    decode_body(
                                                        b,
                                                        rec_curl.request.content_type.as_deref(),
                                                        rec_curl.request.content_encoding.as_deref(),
                                                    )
                                                    .text
                                                });
                                            let curl =
                                                to_curl(&rec_curl.request, body_str.as_deref());
                                            cx.write_to_clipboard(ClipboardItem::new_string(curl));
                                            this.show_toast(
                                                tr(l, "已复制 cURL 命令", "Copied cURL to clipboard"),
                                                false,
                                                cx,
                                            );
                                        }),
                                    ))
                                    .child(action_pill(
                                        "act-code",
                                        "code",
                                        tr(lang, "代码", "Code"),
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            this.drawer = ActiveDrawer::CodeExport;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(action_pill(
                                        "act-star",
                                        "star",
                                        if rec.starred {
                                            tr(lang, "已星标", "Starred")
                                        } else {
                                            tr(lang, "星标", "Star")
                                        },
                                        p,
                                        cx.listener(move |this, _, _, cx| {
                                            this.backend.proxy_state.store.toggle_star(rec_id);
                                            this.refresh_all_snapshots(cx);
                                        }),
                                    ))
                                    .child(action_pill(
                                        "act-har",
                                        "download",
                                        "HAR",
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            let l = this.lang();
                                            let out = tapline_core::AppConfig::data_dir().join(
                                                format!(
                                                    "tapline-export-{}.har",
                                                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                                                ),
                                            );
                                            match this
                                                .backend
                                                .proxy_state
                                                .store
                                                .export_har(&out, true)
                                            {
                                                Ok(n) => this.show_toast(
                                                    match l {
                                                        Language::ZhCn => format!(
                                                            "已脱敏导出 {n} 条请求到 {}",
                                                            out.display()
                                                        ),
                                                        Language::EnUs => format!(
                                                            "Exported {n} redacted requests to {}",
                                                            out.display()
                                                        ),
                                                    },
                                                    false,
                                                    cx,
                                                ),
                                                Err(e) => this.show_toast(format!("{e}"), true, cx),
                                            }
                                        }),
                                    )),
                            )
                            // One-click rule creation strip from the selected request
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
                                            .mr(px(2.0))
                                            .child(tr(lang, "一键建规则:", "Quick Rule:")),
                                    )
                                    .child(action_pill(
                                        "act-quick-mock",
                                        "file-code",
                                        "Mock",
                                        p,
                                        cx.listener(move |this, _, window, cx| {
                                            this.quick_mock_record(&rec_mock, window, cx);
                                        }),
                                    ))
                                    .child(action_pill(
                                        "act-quick-remote",
                                        "arrow-right-left",
                                        tr(lang, "转本地", "Map Local"),
                                        p,
                                        cx.listener(move |this, _, window, cx| {
                                            this.quick_map_remote_record(&rec_remote, window, cx);
                                        }),
                                    ))
                                    .child(action_pill(
                                        "act-quick-rewrite",
                                        "wand-sparkles",
                                        tr(lang, "改写", "Rewrite"),
                                        p,
                                        cx.listener(move |this, _, window, cx| {
                                            this.quick_rewrite_record(&rec_rewrite, window, cx);
                                        }),
                                    ))
                                    .child(action_pill(
                                        "act-quick-bp",
                                        "circle-pause",
                                        tr(lang, "断点", "Break"),
                                        p,
                                        cx.listener(move |this, _, _, cx| {
                                            this.quick_breakpoint_record(&rec_bp, cx);
                                        }),
                                    ))
                                    .child(action_pill(
                                        "act-quick-block",
                                        "ban",
                                        tr(lang, "屏蔽", "Block"),
                                        p,
                                        cx.listener(move |this, _, _, cx| {
                                            this.quick_block_record(&rec_block, cx);
                                        }),
                                    )),
                            ),
                    )
                    // 2. Failure Diagnostic Card (contextual + live state feedback + 1-click undo)
                    .when_some(rec.failure.clone(), |el, fail| {
                        let host_bypass = rec.request.host.clone();
                        let host_insecure = rec.request.host.clone();
                        let (is_bypassed, is_trusted_insecure) = {
                            let cfg = self.backend.proxy_state.config.read();
                            (
                                cfg.rules.should_bypass_ssl(&rec.request.host),
                                cfg.insecure_upstream_hosts
                                    .iter()
                                    .any(|h| h.eq_ignore_ascii_case(&rec.request.host)),
                            )
                        };
                        let kind = fail.kind;
                        let title = match kind {
                            FailureKind::TlsClientRejected => tr(
                                lang,
                                "客户端拒绝了 Tapline 证书（未信任用户证书 / SSL Pinning）",
                                "Client Rejected Tapline CA (Untrusted CA / SSL Pinning)",
                            ),
                            FailureKind::TlsUpstreamError => tr(
                                lang,
                                "目标服务器证书校验失败（可能为开发自签证书）",
                                "Upstream TLS Handshake / Cert Error",
                            ),
                            FailureKind::DnsError => tr(lang, "域名 DNS 解析失败", "DNS Resolution Failed"),
                            FailureKind::ConnectTimeout => {
                                tr(lang, "连接目标服务器超时", "Connection Timeout")
                            }
                            FailureKind::UpstreamRefused => {
                                tr(lang, "目标服务器拒绝连接", "Upstream Connection Refused")
                            }
                            FailureKind::ProxyError => {
                                tr(lang, "上游代理连接失败", "Upstream Proxy Error")
                            }
                            FailureKind::Other => tr(lang, "网络连接错误", "Connection Error"),
                        };
                        let hint_text: String = match kind {
                            FailureKind::TlsClientRejected => {
                                if is_bypassed {
                                    tr(
                                        lang,
                                        "该域名已在 SSL 透传名单中：本条为添加前的历史报错，后续新的连接将直接透传放行不再报错。",
                                        "This host is now in SSL Bypass: this row is a previous failure; new connections will pass through cleanly.",
                                    )
                                    .to_string()
                                } else {
                                    tr(
                                        lang,
                                        "该 App / 客户端拒绝信任 Tapline 根证书（常见于 Android 7+ 正式版 App 忽略用户证书、SSL Pinning 或内置独立证书库）。点击下方「加入 SSL 透传」可立即恢复该域名正常联网（放行后不再解密其 HTTPS 内容）。",
                                        "The client app rejected Tapline Root CA (common on Android 7+ release apps, SSL Pinning, or bundled cert stores). Click 'Bypass SSL' to restore connectivity without decrypting this host.",
                                    )
                                    .to_string()
                                }
                            }
                            FailureKind::TlsUpstreamError => {
                                if is_trusted_insecure {
                                    tr(
                                        lang,
                                        "该域名已加入开发自签证书信任名单：后续新请求将跳过上游证书严格校验并正常解密。",
                                        "Self-signed upstream cert is now trusted for this host; new requests will decrypt normally.",
                                    )
                                    .to_string()
                                } else if is_bypassed {
                                    tr(
                                        lang,
                                        "该域名已在 SSL 透传名单中：后续新连接将直接透传放行。",
                                        "This host is in SSL Bypass; new connections will pass through directly.",
                                    )
                                    .to_string()
                                } else {
                                    tr(
                                        lang,
                                        "Tapline 连接目标服务器时校验其证书失败（常见于内网 / 本地测试服使用自签名证书）。点击「信任开发自签证书」后即可继续正常解密抓包。",
                                        "Upstream server certificate failed verification (common on internal/dev self-signed servers). Click 'Trust Dev Self-Signed Cert' to keep decrypting HTTPS.",
                                    )
                                    .to_string()
                                }
                            }
                            _ => fail.hint.clone(),
                        };

                        el.child(
                            div()
                                .m(px(10.0))
                                .p(px(12.0))
                                .rounded(p.control_radius)
                                .bg(p.danger_soft)
                                .border_1()
                                .border_color(p.danger.opacity(0.45))
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_size(FS_13)
                                        .font_weight(WEIGHT_SEMIBOLD)
                                        .text_color(p.danger)
                                        .child(lucide("triangle-alert").xsmall())
                                        .child(div().flex_1().min_w_0().child(title)),
                                )
                                .child(
                                    div()
                                        .mono_text()
                                        .text_size(FS_12)
                                        .text_color(p.ink)
                                        .child(fail.message),
                                )
                                .child(
                                    div()
                                        .text_size(FS_12)
                                        .text_color(p.ink_2)
                                        .child(hint_text),
                                )
                                .when(kind == FailureKind::TlsClientRejected, |card| {
                                    let hb = host_bypass.clone();
                                    card.child(
                                        div()
                                            .pt(px(4.0))
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(8.0))
                                            .map(|row| {
                                                if is_bypassed {
                                                    let hb_undo = hb.clone();
                                                    row.child(
                                                        div()
                                                            .max_w_full()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .px(px(10.0))
                                                            .py(px(5.0))
                                                            .rounded(R_4)
                                                            .bg(p.success_soft)
                                                            .border_1()
                                                            .border_color(p.success.opacity(0.45))
                                                            .text_color(p.success)
                                                            .text_size(FS_11)
                                                            .font_weight(WEIGHT_SEMIBOLD)
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child(lucide("check").xsmall())
                                                            .child(
                                                                div().truncate().child(format!(
                                                                    "{} {}",
                                                                    tr(lang, "已加入 SSL 透传:", "SSL Bypassed:"),
                                                                    rec.request.host
                                                                )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("fail-undo-bypass")
                                                            .flex_shrink_0()
                                                            .px(px(9.0))
                                                            .py(px(5.0))
                                                            .rounded(R_4)
                                                            .cursor_pointer()
                                                            .bg(p.control)
                                                            .border_1()
                                                            .border_color(p.stroke_strong)
                                                            .hover(|s| s.bg(p.control_hover))
                                                            .text_color(p.ink_2)
                                                            .text_size(FS_11)
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.remove_host_from_ssl_bypass(
                                                                        &hb_undo,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(tr(lang, "撤销透传", "Undo Bypass")),
                                                    )
                                                } else {
                                                    row.child(
                                                        div()
                                                            .id("fail-add-bypass")
                                                            .max_w_full()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .px(px(10.0))
                                                            .py(px(5.0))
                                                            .rounded(R_4)
                                                            .cursor_pointer()
                                                            .bg(p.danger)
                                                            .hover(|s| s.opacity(0.9))
                                                            .text_color(rgb(0xffffff))
                                                            .text_size(FS_11)
                                                            .font_weight(WEIGHT_SEMIBOLD)
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.add_host_to_ssl_bypass(
                                                                        &hb,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(
                                                                div().truncate().child(format!(
                                                                    "{} {}",
                                                                    tr(lang, "加入 SSL 透传:", "Bypass SSL:"),
                                                                    rec.request.host
                                                                )),
                                                            ),
                                                    )
                                                }
                                            }),
                                    )
                                })
                                .when(kind == FailureKind::TlsUpstreamError, |card| {
                                    let hb = host_bypass.clone();
                                    let hi = host_insecure.clone();
                                    card.child(
                                        div()
                                            .pt(px(4.0))
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(8.0))
                                            .map(|row| {
                                                if is_trusted_insecure {
                                                    let hi_undo = hi.clone();
                                                    row.child(
                                                        div()
                                                            .max_w_full()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .px(px(10.0))
                                                            .py(px(5.0))
                                                            .rounded(R_4)
                                                            .bg(p.success_soft)
                                                            .border_1()
                                                            .border_color(p.success.opacity(0.45))
                                                            .text_color(p.success)
                                                            .text_size(FS_11)
                                                            .font_weight(WEIGHT_SEMIBOLD)
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child(lucide("check").xsmall())
                                                            .child(
                                                                div().truncate().child(format!(
                                                                    "{} {}",
                                                                    tr(
                                                                        lang,
                                                                        "已信任自签证书:",
                                                                        "Trusted Self-Signed:"
                                                                    ),
                                                                    rec.request.host
                                                                )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("fail-undo-insecure")
                                                            .flex_shrink_0()
                                                            .px(px(9.0))
                                                            .py(px(5.0))
                                                            .rounded(R_4)
                                                            .cursor_pointer()
                                                            .bg(p.control)
                                                            .border_1()
                                                            .border_color(p.stroke_strong)
                                                            .hover(|s| s.bg(p.control_hover))
                                                            .text_color(p.ink_2)
                                                            .text_size(FS_11)
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.remove_host_from_insecure_dev(
                                                                        &hi_undo,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(tr(lang, "撤销信任", "Undo")),
                                                    )
                                                } else if is_bypassed {
                                                    let hb_undo = hb.clone();
                                                    row.child(
                                                        div()
                                                            .max_w_full()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .px(px(10.0))
                                                            .py(px(5.0))
                                                            .rounded(R_4)
                                                            .bg(p.success_soft)
                                                            .border_1()
                                                            .border_color(p.success.opacity(0.45))
                                                            .text_color(p.success)
                                                            .text_size(FS_11)
                                                            .font_weight(WEIGHT_SEMIBOLD)
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child(lucide("check").xsmall())
                                                            .child(
                                                                div().truncate().child(format!(
                                                                    "{} {}",
                                                                    tr(lang, "已加入 SSL 透传:", "SSL Bypassed:"),
                                                                    rec.request.host
                                                                )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("fail-undo-bypass-up")
                                                            .flex_shrink_0()
                                                            .px(px(9.0))
                                                            .py(px(5.0))
                                                            .rounded(R_4)
                                                            .cursor_pointer()
                                                            .bg(p.control)
                                                            .border_1()
                                                            .border_color(p.stroke_strong)
                                                            .hover(|s| s.bg(p.control_hover))
                                                            .text_color(p.ink_2)
                                                            .text_size(FS_11)
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.remove_host_from_ssl_bypass(
                                                                        &hb_undo,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(tr(lang, "撤销透传", "Undo Bypass")),
                                                    )
                                                } else {
                                                    row.child(
                                                        div()
                                                            .id("fail-allow-insecure")
                                                            .max_w_full()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .px(px(10.0))
                                                            .py(px(5.0))
                                                            .rounded(R_4)
                                                            .cursor_pointer()
                                                            .bg(p.accent)
                                                            .hover(|s| s.opacity(0.9))
                                                            .text_color(p.on_accent)
                                                            .text_size(FS_11)
                                                            .font_weight(WEIGHT_SEMIBOLD)
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.add_host_to_insecure_dev(
                                                                        &hi,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(
                                                                div().truncate().child(format!(
                                                                    "{} {}",
                                                                    tr(
                                                                        lang,
                                                                        "信任开发自签证书:",
                                                                        "Trust Dev Self-Signed:"
                                                                    ),
                                                                    rec.request.host
                                                                )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("fail-add-bypass-upstream")
                                                            .flex_shrink_0()
                                                            .px(px(10.0))
                                                            .py(px(5.0))
                                                            .rounded(R_4)
                                                            .cursor_pointer()
                                                            .bg(p.control)
                                                            .border_1()
                                                            .border_color(p.stroke_strong)
                                                            .hover(|s| s.bg(p.control_hover))
                                                            .text_color(p.ink)
                                                            .text_size(FS_11)
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.add_host_to_ssl_bypass(
                                                                        &hb,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(tr(lang, "改为 SSL 透传", "Bypass SSL Instead")),
                                                    )
                                                }
                                            }),
                                    )
                                }),
                        )
                    })
                    // 3. Request / Response Switcher + Tab Bar
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .bg(p.surface_raised)
                            .border_b_1()
                            .border_color(p.stroke)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .p(px(2.0))
                                    .rounded(p.control_radius)
                                    .bg(p.canvas)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .flex()
                                    .gap(px(2.0))
                                    .child(self.side_btn(tr(lang, "请求", "Request"), InspectorSide::Request, p, cx))
                                    .child(self.side_btn(tr(lang, "响应", "Response"), InspectorSide::Response, p, cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(self.tab_btn(tr(lang, "请求头", "Headers"), InspectorTab::Headers, p, cx))
                                    .child(self.tab_btn(tr(lang, "正文", "Body"), InspectorTab::Body, p, cx))
                                    .when(
                                        rec.protocol == Protocol::Sse || !rec.sse_events.is_empty(),
                                        |el| el.child(self.tab_btn("AI / SSE", InspectorTab::AiSse, p, cx)),
                                    )
                                    .when(
                                        rec.protocol == Protocol::WebSocket || !rec.ws_frames.is_empty(),
                                        |el| {
                                            el.child(self.tab_btn(
                                                tr(lang, "WS 帧", "WS Frames"),
                                                InspectorTab::WsFrames,
                                                p,
                                                cx,
                                            ))
                                        },
                                    )
                                    .child(self.tab_btn(tr(lang, "耗时", "Timing"), InspectorTab::Timing, p, cx))
                                    .child(self.tab_btn(tr(lang, "概览", "Overview"), InspectorTab::Overview, p, cx)),
                            ),
                    )
                    // 4. Scrollable Inspector Content
                    .child(
                        div()
                            .id("inspector-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(12.0))
                            .child(match self.inspector_tab {
                                InspectorTab::Headers => {
                                    self.render_headers_tab(&rec, p, cx).into_any_element()
                                }
                                InspectorTab::Body => {
                                    self.render_body_tab(&rec, p, cx).into_any_element()
                                }
                                InspectorTab::AiSse => {
                                    self.render_ai_sse_tab(&rec, p, cx).into_any_element()
                                }
                                InspectorTab::WsFrames => {
                                    self.render_ws_tab(&rec, p).into_any_element()
                                }
                                InspectorTab::Timing => {
                                    self.render_timing_tab(&rec, p).into_any_element()
                                }
                                InspectorTab::Overview => {
                                    self.render_overview_tab(&rec, p, cx).into_any_element()
                                }
                            }),
                    ),
            )
            .into_any_element()
    }

    fn side_btn(
        &self,
        label: &'static str,
        side: InspectorSide,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.inspector_side == side;
        div()
            .id(("insp-side", side as usize))
            .h(px(22.0))
            .px(px(9.0))
            .rounded(R_4)
            .cursor_pointer()
            .bg(if active { p.control_active } else { gpui_kit::transparent_black() })
            .flex()
            .items_center()
            .text_size(FS_11)
            .font_weight(if active { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
            .text_color(if active { p.ink } else { p.ink_2 })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.inspector_side = side;
                cx.notify();
            }))
            .child(label)
    }

    fn tab_btn(
        &self,
        label: &'static str,
        tab: InspectorTab,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.inspector_tab == tab;
        div()
            .id(("insp-tab", tab as usize))
            .h(px(24.0))
            .px(px(8.0))
            .rounded(R_4)
            .cursor_pointer()
            .bg(if active { p.row_selected } else { gpui_kit::transparent_black() })
            .hover(|s| s.bg(p.control_hover))
            .flex()
            .items_center()
            .text_size(FS_11)
            .font_weight(if active { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
            .text_color(if active { p.accent } else { p.ink_2 })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.inspector_tab = tab;
                cx.notify();
            }))
            .child(label)
    }

    fn render_headers_tab(
        &self,
        rec: &TrafficRecord,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let headers = match self.inspector_side {
            InspectorSide::Request => rec.request.headers.clone(),
            InspectorSide::Response => rec
                .response
                .as_ref()
                .map(|r| r.headers.clone())
                .unwrap_or_default(),
        };
        let query_params = if self.inspector_side == InspectorSide::Request {
            rec.request.query_params()
        } else {
            Vec::new()
        };
        let jwt = find_jwt_in_headers(&headers);

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when_some(jwt, |el, decoded| {
                el.child(
                    div()
                        .p(px(10.0))
                        .rounded(p.control_radius)
                        .bg(p.purple_soft)
                        .border_1()
                        .border_color(p.purple.opacity(0.4))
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
                                        .text_size(FS_12)
                                        .font_weight(WEIGHT_SEMIBOLD)
                                        .text_color(p.purple)
                                        .child(tr(lang, "已自动识别 JWT 令牌", "JWT Token Detected")),
                                )
                                .when_some(decoded.expires_at, |row, exp| {
                                    let is_exp = decoded.expired.unwrap_or(false);
                                    row.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(R_4)
                                            .bg(if is_exp { p.danger_soft } else { p.success_soft })
                                            .text_size(FS_11)
                                            .text_color(if is_exp { p.danger } else { p.success })
                                            .child(if is_exp {
                                                format!("{}: {exp}", tr(lang, "已过期", "Expired"))
                                            } else {
                                                format!("{}: {exp}", tr(lang, "有效期至", "Valid until"))
                                            }),
                                    )
                                }),
                        )
                        .child(render_highlighted_json(&decoded.payload_pretty, p)),
                )
            })
            .when(!query_params.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(FS_11)
                                .font_weight(WEIGHT_SEMIBOLD)
                                .text_color(p.ink_3)
                                .child(format!(
                                    "{} ({})",
                                    tr(lang, "查询参数", "QUERY PARAMETERS"),
                                    query_params.len()
                                )),
                        )
                        .child(
                            div()
                                .rounded(p.control_radius)
                                .border_1()
                                .border_color(p.stroke)
                                .overflow_hidden()
                                .children(query_params.into_iter().enumerate().map(|(i, (k, v))| {
                                    div()
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .bg(if i % 2 == 1 { p.row_alt } else { gpui_kit::transparent_black() })
                                        .flex()
                                        .gap(px(10.0))
                                        .mono_text()
                                        .text_size(p.mono_fs)
                                        .child(div().w(px(150.0)).text_color(p.syn_key).child(k))
                                        .child(div().flex_1().text_color(p.ink).child(v))
                                })),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .text_color(p.ink_3)
                            .child(format!("{} ({})", tr(lang, "头部字段", "HEADERS"), headers.len())),
                    )
                    .child(
                        div()
                            .rounded(p.control_radius)
                            .border_1()
                            .border_color(p.stroke)
                            .overflow_hidden()
                            .children(headers.into_iter().enumerate().map(|(i, h)| {
                                let copy_val = h.value.clone();
                                div()
                                    .id(("hdr-row", i))
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .bg(if i % 2 == 1 {
                                        p.row_alt
                                    } else {
                                        gpui_kit::transparent_black()
                                    })
                                    .hover(|s| s.bg(p.row_hover))
                                    .cursor_pointer()
                                    .flex()
                                    .gap(px(10.0))
                                    .mono_text()
                                    .text_size(p.mono_fs)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let l = this.lang();
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy_val.clone(),
                                        ));
                                        this.show_toast(
                                            tr(l, "已复制 Header 值", "Copied header value"),
                                            false,
                                            cx,
                                        );
                                    }))
                                    .child(
                                        div()
                                            .w(px(176.0))
                                            .flex_shrink_0()
                                            .text_color(p.syn_key)
                                            .child(h.name),
                                    )
                                    .child(div().flex_1().min_w_0().text_color(p.ink).child(h.value))
                            })),
                    ),
            )
    }

    fn render_body_tab(
        &self,
        rec: &TrafficRecord,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let (body_ref, ct, ce) = match self.inspector_side {
            InspectorSide::Request => (
                &rec.request.body,
                rec.request.content_type.as_deref(),
                rec.request.content_encoding.as_deref(),
            ),
            InspectorSide::Response => match &rec.response {
                Some(r) => (
                    &r.body,
                    r.content_type.as_deref(),
                    r.content_encoding.as_deref(),
                ),
                None => {
                    return div()
                        .text_size(FS_12)
                        .text_color(p.ink_3)
                        .child(tr(lang, "暂无响应正文。", "No response body yet."))
                        .into_any_element();
                }
            },
        };

        let raw = self
            .backend
            .proxy_state
            .store
            .bodies
            .load(body_ref)
            .unwrap_or_default();
        if raw.is_empty() {
            return div()
                .text_size(FS_12)
                .text_color(p.ink_3)
                .child(tr(lang, "空正文 (0 B)。", "Empty body (0 B)."))
                .into_any_element();
        }

        let decoded = decode_body(raw, ct, ce);
        let is_pretty_json = self.body_view_mode == BodyViewMode::Pretty
            && matches!(decoded.kind, BodyKind::Json | BodyKind::GraphQl)
            && decoded.pretty_text.is_some();

        let display_text = match self.body_view_mode {
            BodyViewMode::Pretty => decoded
                .pretty_text
                .clone()
                .or_else(|| decoded.text.clone())
                .unwrap_or_else(|| format_hex_dump(&decoded.decoded_bytes, 4096)),
            BodyViewMode::Raw => decoded
                .text
                .clone()
                .unwrap_or_else(|| format_hex_dump(&decoded.decoded_bytes, 4096)),
            BodyViewMode::Hex => format_hex_dump(&decoded.decoded_bytes, 8192),
        };
        let copy_text = display_text.clone();
        let ext_text = display_text.clone();
        let codec_text = display_text.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(4.0))
                            .child(self.body_mode_btn(tr(lang, "格式化", "Pretty"), BodyViewMode::Pretty, p, cx))
                            .child(self.body_mode_btn(tr(lang, "原文", "Raw"), BodyViewMode::Raw, p, cx))
                            .child(self.body_mode_btn(tr(lang, "十六进制", "Hex"), BodyViewMode::Hex, p, cx))
                            .when(decoded.was_decompressed, |el| {
                                el.child(
                                    div()
                                        .ml(px(4.0))
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(R_4)
                                        .bg(p.success_soft)
                                        .text_size(px(10.0))
                                        .text_color(p.success)
                                        .child(format!(
                                            "{} {}→{}",
                                            decoded.encoding.as_deref().unwrap_or("gzip"),
                                            format_bytes(decoded.raw_bytes.len()),
                                            format_bytes(decoded.decoded_bytes.len())
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(action_pill(
                                "body-copy",
                                "copy",
                                tr(lang, "复制", "Copy"),
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    let l = this.lang();
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_text.clone(),
                                    ));
                                    this.show_toast(tr(l, "已复制正文", "Copied body"), false, cx);
                                }),
                            ))
                            .child(action_pill(
                                "body-codec",
                                "binary",
                                tr(lang, "编解码", "Decode"),
                                p,
                                cx.listener(move |this, _, window, cx| {
                                    this.codec_input.update(cx, |s, cx| {
                                        s.set_value(codec_text.clone(), window, cx)
                                    });
                                    this.page = MainPage::Codec;
                                    this.drawer = ActiveDrawer::None;
                                    cx.notify();
                                }),
                            ))
                            .child(action_pill(
                                "body-ext",
                                "external-link",
                                tr(lang, "编辑器", "Editor"),
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    let l = this.lang();
                                    match this.backend.open_in_external_editor(&ext_text, "json") {
                                        Ok(path) => this.show_toast(
                                            format!("{} {}", tr(l, "已打开", "Opened"), path.display()),
                                            false,
                                            cx,
                                        ),
                                        Err(e) => this.show_toast(format!("{e}"), true, cx),
                                    }
                                }),
                            )),
                    ),
            )
            // Body content: syntax-colored JSON with line numbers, or clean mono block
            .child(if is_pretty_json && display_text.len() <= 64_000 {
                render_highlighted_json(&display_text, p).into_any_element()
            } else {
                let truncated = if display_text.len() > 120_000 {
                    format!(
                        "{}\n\n... [显示已截断至 120 KB，完整 {} 可通过复制或外部编辑器查看]",
                        &display_text[..display_text.floor_char_boundary(120_000)],
                        format_bytes(display_text.len())
                    )
                } else {
                    display_text
                };
                div()
                    .p(px(10.0))
                    .rounded(p.control_radius)
                    .bg(p.surface_raised)
                    .border_1()
                    .border_color(p.stroke)
                    .mono_text()
                    .text_size(p.mono_fs)
                    .text_color(p.ink)
                    .child(truncated)
                    .into_any_element()
            })
            .into_any_element()
    }

    fn body_mode_btn(
        &self,
        label: &'static str,
        mode: BodyViewMode,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.body_view_mode == mode;
        div()
            .id(("bmode", mode as usize))
            .h(px(22.0))
            .px(px(8.0))
            .rounded(R_4)
            .cursor_pointer()
            .bg(if active { p.row_selected } else { p.control })
            .border_1()
            .border_color(if active { p.accent.opacity(0.45) } else { p.stroke })
            .flex()
            .items_center()
            .text_size(FS_11)
            .text_color(if active { p.accent } else { p.ink_2 })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.body_view_mode = mode;
                cx.notify();
            }))
            .child(label)
    }

    fn render_ai_sse_tab(
        &self,
        rec: &TrafficRecord,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let assembled = assemble_llm_stream(&rec.sse_events);
        let content_copy = assembled.content.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .p(px(10.0))
                    .rounded(p.control_radius)
                    .bg(p.surface_raised)
                    .border_1()
                    .border_color(p.stroke)
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(R_4)
                                    .bg(p.purple_soft)
                                    .text_size(FS_11)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.purple)
                                    .child(assembled.provider.label()),
                            )
                            .when_some(assembled.model.clone(), |el, m| {
                                el.child(
                                    div()
                                        .mono_text()
                                        .text_size(FS_12)
                                        .font_weight(WEIGHT_MEDIUM)
                                        .text_color(p.ink)
                                        .child(m),
                                )
                            })
                            .child(
                                div()
                                    .mono_text()
                                    .text_size(FS_11)
                                    .text_color(p.ink_2)
                                    .child(format!("{} {}", assembled.chunk_count, tr(lang, "分片", "chunks"))),
                            )
                            .when_some(assembled.first_token_ms, |el, ms| {
                                el.child(
                                    div()
                                        .mono_text()
                                        .text_size(FS_11)
                                        .text_color(p.success)
                                        .child(format!("TTFT: {ms}ms")),
                                )
                            })
                            .when(
                                assembled.input_tokens.is_some()
                                    || assembled.output_tokens.is_some(),
                                |el| {
                                    el.child(
                                        div()
                                            .mono_text()
                                            .text_size(FS_11)
                                            .text_color(p.info)
                                            .child(format!(
                                                "Tokens: {} / {}",
                                                assembled
                                                    .input_tokens
                                                    .map(|v| v.to_string())
                                                    .unwrap_or_else(|| "-".into()),
                                                assembled
                                                    .output_tokens
                                                    .map(|v| v.to_string())
                                                    .unwrap_or_else(|| "-".into())
                                            )),
                                    )
                                },
                            ),
                    )
                    .when(!assembled.content.is_empty(), |el| {
                        el.child(action_pill(
                            "sse-copy-assembled",
                            "copy",
                            tr(lang, "复制完整回复", "Copy Reply"),
                            p,
                            cx.listener(move |this, _, _, cx| {
                                let l = this.lang();
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    content_copy.clone(),
                                ));
                                this.show_toast(
                                    tr(l, "已复制 AI 拼接正文", "Copied assembled LLM output"),
                                    false,
                                    cx,
                                );
                            }),
                        ))
                    }),
            )
            .when(!assembled.reasoning.is_empty(), |el| {
                el.child(
                    div()
                        .p(px(10.0))
                        .rounded(p.control_radius)
                        .bg(p.warning_soft.opacity(0.55))
                        .border_1()
                        .border_color(p.warning.opacity(0.35))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(FS_11)
                                .font_weight(WEIGHT_SEMIBOLD)
                                .text_color(p.warning)
                                .child(tr(lang, "思考 / 推理过程", "REASONING / THINKING")),
                        )
                        .child(
                            div()
                                .text_size(FS_12)
                                .text_color(p.ink_2)
                                .child(assembled.reasoning.clone()),
                        ),
                )
            })
            .when(!assembled.content.is_empty(), |el| {
                el.child(
                    div()
                        .p(px(12.0))
                        .rounded(p.control_radius)
                        .bg(p.surface_raised)
                        .border_1()
                        .border_color(p.stroke_strong)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(FS_11)
                                .font_weight(WEIGHT_SEMIBOLD)
                                .text_color(p.accent)
                                .child(tr(lang, "AI 流式拼接输出", "ASSEMBLED OUTPUT")),
                        )
                        .child(
                            div()
                                .text_size(p.ui_fs)
                                .text_color(p.ink)
                                .child(assembled.content.clone()),
                        ),
                )
            })
            .when(!assembled.tool_calls.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(FS_11)
                                .font_weight(WEIGHT_SEMIBOLD)
                                .text_color(p.purple)
                                .child(format!(
                                    "{} ({})",
                                    tr(lang, "工具调用", "TOOL CALLS"),
                                    assembled.tool_calls.len()
                                )),
                        )
                        .children(assembled.tool_calls.iter().map(|tc| {
                            div()
                                .p(px(8.0))
                                .rounded(p.control_radius)
                                .bg(p.surface_raised)
                                .border_1()
                                .border_color(p.stroke)
                                .mono_text()
                                .text_size(p.mono_fs)
                                .child(format!("{}({})", tc.name, tc.arguments))
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .text_color(p.ink_3)
                            .child(format!(
                                "{} ({})",
                                tr(lang, "原始 SSE 事件流", "RAW SSE EVENTS"),
                                rec.sse_events.len()
                            )),
                    )
                    .children(rec.sse_events.iter().take(200).map(|ev| {
                        div()
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(R_4)
                            .bg(p.row_alt)
                            .flex()
                            .gap(px(8.0))
                            .mono_text()
                            .text_size(FS_11)
                            .child(
                                div()
                                    .w(px(58.0))
                                    .flex_shrink_0()
                                    .text_color(p.ink_3)
                                    .child(format!("+{}ms", ev.timestamp_ms)),
                            )
                            .when_some(ev.event.clone(), |row, ev_name| {
                                row.child(
                                    div()
                                        .px(px(4.0))
                                        .rounded(px(3.0))
                                        .bg(p.info_soft)
                                        .text_color(p.info)
                                        .child(ev_name),
                                )
                            })
                            .child(div().flex_1().min_w_0().text_color(p.ink_2).child(ev.data.clone()))
                    })),
            )
    }

    fn render_ws_tab(&self, rec: &TrafficRecord, p: Palette) -> impl IntoElement {
        let lang = self.lang();
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(FS_11)
                    .font_weight(WEIGHT_SEMIBOLD)
                    .text_color(p.ink_3)
                    .child(format!(
                        "{} ({})",
                        tr(lang, "WEBSOCKET 帧记录", "WEBSOCKET FRAMES"),
                        rec.ws_frames.len()
                    )),
            )
            .when(rec.ws_frames.is_empty(), |el| {
                el.child(
                    div()
                        .text_size(FS_12)
                        .text_color(p.ink_3)
                        .child(tr(lang, "暂未捕获到 WebSocket 数据帧。", "No WebSocket frames captured yet.")),
                )
            })
            .children(rec.ws_frames.iter().map(|f| {
                let is_out = f.direction == WsDirection::ClientToServer;
                div()
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(R_4)
                    .bg(p.surface_raised)
                    .border_1()
                    .border_color(p.stroke)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .mono_text()
                    .text_size(FS_11)
                    .child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(3.0))
                            .bg(if is_out { p.info_soft } else { p.success_soft })
                            .text_color(if is_out { p.info } else { p.success })
                            .child(if is_out {
                                tr(lang, "↑ 发送", "↑ SEND")
                            } else {
                                tr(lang, "↓ 接收", "↓ RECV")
                            }),
                    )
                    .child(div().text_color(p.purple).child(f.opcode.label()))
                    .child(
                        div()
                            .text_color(p.ink_3)
                            .child(format!("+{}ms · {} B", f.timestamp_ms, f.payload_len)),
                    )
                    .child(div().flex_1().min_w_0().text_color(p.ink).child(f.preview.clone()))
            }))
    }

    fn render_timing_tab(&self, rec: &TrafficRecord, p: Palette) -> impl IntoElement {
        let lang = self.lang();
        let total = rec.timing.total_ms.unwrap_or(1.0).max(0.1);
        let tcp = rec.timing.tcp_ms.unwrap_or(0.0);
        let tls = rec.timing.tls_ms.unwrap_or(0.0);
        let ttfb = rec.timing.ttfb_ms.unwrap_or(0.0);
        let download = (total - ttfb).max(0.0);

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .when(rec.timing.via_upstream, |el| {
                el.child(
                    div()
                        .p(px(8.0))
                        .rounded(p.control_radius)
                        .bg(p.info_soft)
                        .border_1()
                        .border_color(p.info.opacity(0.35))
                        .text_size(FS_11)
                        .text_color(p.info)
                        .child(tr(
                            lang,
                            "提示：当前请求经过了上游代理，TCP 建连耗时反映的是连接上游代理的耗时而非源站。",
                            "Note: Traffic went through an Upstream Proxy. TCP connect time reflects connecting to the upstream proxy rather than the origin server.",
                        )),
                )
            })
            .child(timing_bar_row(tr(lang, "TCP 建连", "TCP Connect"), tcp, total, p.info, p))
            .child(timing_bar_row(tr(lang, "TLS 握手", "TLS Handshake"), tls, total, p.purple, p))
            .child(timing_bar_row(tr(lang, "等待首字节 (TTFB)", "Waiting (TTFB)"), ttfb, total, p.success, p))
            .child(timing_bar_row(tr(lang, "正文下载", "Content Download"), download, total, p.warning, p))
            .child(
                div()
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(p.stroke)
                    .flex()
                    .justify_between()
                    .mono_text()
                    .text_size(FS_12)
                    .font_weight(WEIGHT_SEMIBOLD)
                    .child(tr(lang, "总耗时", "Total Duration"))
                    .child(format!("{total:.1} ms")),
            )
    }

    fn render_overview_tab(
        &self,
        rec: &TrafficRecord,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let rec_id = rec.id;
        let colors = [
            (RowColor::None, tr(lang, "无", "None"), p.control),
            (RowColor::Red, tr(lang, "红", "Red"), p.danger),
            (RowColor::Amber, tr(lang, "琥珀", "Amber"), p.warning),
            (RowColor::Green, tr(lang, "绿", "Green"), p.success),
            (RowColor::Blue, tr(lang, "蓝", "Blue"), p.info),
            (RowColor::Purple, tr(lang, "紫", "Purple"), p.purple),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .rounded(p.control_radius)
                    .border_1()
                    .border_color(p.stroke)
                    .overflow_hidden()
                    .child(kv_row("URL", &rec.request.url, p, false))
                    .child(kv_row(tr(lang, "协议", "Protocol"), rec.protocol.label(), p, true))
                    .child(kv_row(tr(lang, "来源应用", "Process"), rec.app_label(), p, false))
                    .child(kv_row(
                        tr(lang, "程序路径", "Executable"),
                        rec.process
                            .as_ref()
                            .and_then(|pr| pr.path.as_deref())
                            .unwrap_or("-"),
                        p,
                        true,
                    ))
                    .child(kv_row(tr(lang, "客户端地址", "Client Addr"), &rec.client_addr, p, false))
                    .child(kv_row(
                        tr(lang, "开始时间", "Started"),
                        &rec.started_at.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string(),
                        p,
                        true,
                    )),
            )
            .when(!rec.rule_hits.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(FS_11)
                                .font_weight(WEIGHT_SEMIBOLD)
                                .text_color(p.ink_3)
                                .child(tr(lang, "命中的规则", "MATCHED RULES")),
                        )
                        .children(rec.rule_hits.iter().map(|h| {
                            div()
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(R_4)
                                .bg(p.purple_soft)
                                .text_size(FS_12)
                                .text_color(p.purple)
                                .child(format!("[{}] {}", h.kind, h.rule_name))
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(FS_11)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .text_color(p.ink_3)
                            .child(tr(lang, "颜色标记与备注", "COLOR MARKER & NOTE")),
                    )
                    .child(div().flex().items_center().gap(px(6.0)).children(
                        colors.into_iter().enumerate().map(|(ix, (col, label, swatch))| {
                            let active = rec.color == col;
                            div()
                                .id(("col-pick", ix))
                                .h(px(24.0))
                                .px(px(8.0))
                                .rounded(R_4)
                                .cursor_pointer()
                                .border_1()
                                .border_color(if active { p.accent } else { p.stroke })
                                .bg(p.control)
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(FS_11)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.backend.proxy_state.store.set_color(rec_id, col);
                                    this.refresh_all_snapshots(cx);
                                }))
                                .child(div().size(px(9.0)).rounded_full().bg(swatch))
                                .child(label)
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(div().flex_1().child(Input::new(&self.note_input).small()))
                            .child(
                                div()
                                    .id("btn-save-note")
                                    .px(px(12.0))
                                    .rounded(p.control_radius)
                                    .cursor_pointer()
                                    .bg(p.accent)
                                    .text_color(p.on_accent)
                                    .flex()
                                    .items_center()
                                    .text_size(FS_12)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let l = this.lang();
                                        let text = this.note_input.read(cx).value().to_string();
                                        this.backend.proxy_state.store.set_note(rec_id, text);
                                        this.refresh_all_snapshots(cx);
                                        this.show_toast(
                                            tr(l, "备注已保存", "Note saved"),
                                            false,
                                            cx,
                                        );
                                    }))
                                    .child(tr(lang, "保存备注", "Save Note")),
                            )
                            .when(!rec.note.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id("btn-clear-note")
                                        .px(px(10.0))
                                        .rounded(p.control_radius)
                                        .cursor_pointer()
                                        .bg(p.control)
                                        .border_1()
                                        .border_color(p.stroke)
                                        .hover(|s| s.bg(p.control_hover))
                                        .flex()
                                        .items_center()
                                        .text_size(FS_11)
                                        .text_color(p.ink_2)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let l = this.lang();
                                            this.note_input
                                                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                            this.backend
                                                .proxy_state
                                                .store
                                                .set_note(rec_id, String::new());
                                            this.refresh_all_snapshots(cx);
                                            this.show_toast(tr(l, "已清空备注", "Note cleared"), false, cx);
                                        }))
                                        .child(tr(lang, "清空", "Clear")),
                                )
                            }),
                    ),
            )
    }
}

/// Crisp, zero-overhead JSON syntax highlighter with line numbers.
fn render_highlighted_json(pretty_json: &str, p: Palette) -> impl IntoElement {
    let lines: Vec<&str> = pretty_json.lines().take(600).collect();
    div()
        .py(px(8.0))
        .rounded(p.control_radius)
        .bg(p.surface_raised)
        .border_1()
        .border_color(p.stroke)
        .mono_text()
        .text_size(p.mono_fs)
        .flex()
        .flex_col()
        .children(lines.into_iter().enumerate().map(|(ix, line)| {
            let trimmed = line.trim_start();
            let indent = &line[..line.len() - trimmed.len()];

            let content = if let Some(colon_pos) = find_json_key_colon(trimmed) {
                let key_part = &trimmed[..colon_pos];
                let val_part = &trimmed[colon_pos + 1..];
                let val_trim = val_part.trim_start();
                let val_color = classify_json_val_color(val_trim, p);
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .child(indent.to_string())
                    .child(div().text_color(p.syn_key).child(key_part.to_string()))
                    .child(div().text_color(p.syn_punct).child(": "))
                    .child(div().text_color(val_color).child(val_trim.to_string()))
                    .into_any_element()
            } else {
                let col = classify_json_val_color(trimmed, p);
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(col)
                    .child(line.to_string())
                    .into_any_element()
            };

            div()
                .px(px(8.0))
                .py(px(1.0))
                .hover(|s| s.bg(p.row_hover))
                .flex()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(32.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_color(p.ink_3)
                        .child((ix + 1).to_string()),
                )
                .child(content)
        }))
}

fn find_json_key_colon(trimmed: &str) -> Option<usize> {
    if !trimmed.starts_with('"') {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut i = 1;
    let mut escaped = false;
    while i < bytes.len() {
        if escaped {
            escaped = false;
        } else if bytes[i] == b'\\' {
            escaped = true;
        } else if bytes[i] == b'"' {
            let rest = &trimmed[i + 1..];
            if let Some(colon_off) = rest.find(':') {
                if rest[..colon_off].trim().is_empty() {
                    return Some(i + 1 + colon_off);
                }
            }
            return None;
        }
        i += 1;
    }
    None
}

fn classify_json_val_color(s: &str, p: Palette) -> Hsla {
    let clean = s.trim_end_matches(',');
    if clean.starts_with('"') {
        p.syn_string
    } else if clean == "true" || clean == "false" || clean == "null" {
        p.syn_bool
    } else if clean
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || c == '-')
    {
        p.syn_number
    } else {
        p.syn_punct
    }
}

fn action_pill(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    p: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(24.0))
        .px(px(8.0))
        .rounded(R_4)
        .cursor_pointer()
        .bg(p.control)
        .border_1()
        .border_color(p.stroke)
        .hover(move |s| s.bg(p.control_hover))
        .flex()
        .items_center()
        .gap(px(4.0))
        .text_size(FS_11)
        .text_color(p.ink_2)
        .on_click(on_click)
        .child(lucide(icon_name).xsmall())
        .child(label)
}

fn timing_bar_row(label: &'static str, ms: f64, total: f64, color: Hsla, p: Palette) -> impl IntoElement {
    let ratio = (ms / total).clamp(0.0, 1.0) as f32;
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .text_size(FS_12)
        .child(div().w(px(130.0)).text_color(p.ink_2).child(label))
        .child(
            div()
                .flex_1()
                .h(px(8.0))
                .rounded(px(4.0))
                .bg(p.surface_raised)
                .child(div().h_full().w(relative(ratio)).rounded(px(4.0)).bg(color)),
        )
        .child(
            div()
                .w(px(72.0))
                .text_right()
                .mono_text()
                .text_size(FS_11)
                .text_color(p.ink)
                .child(format!("{ms:.1} ms")),
        )
}

fn kv_row(k: &str, v: &str, p: Palette, alt: bool) -> impl IntoElement {
    div()
        .px(px(8.0))
        .py(px(5.0))
        .bg(if alt { p.row_alt } else { gpui_kit::transparent_black() })
        .flex()
        .gap(px(10.0))
        .text_size(FS_12)
        .child(div().w(px(110.0)).flex_shrink_0().text_color(p.ink_3).child(k.to_string()))
        .child(div().flex_1().min_w_0().mono_text().text_color(p.ink).child(v.to_string()))
}
