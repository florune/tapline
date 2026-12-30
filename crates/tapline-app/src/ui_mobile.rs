use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qrcode::{Color as QrColor, QrCode};
use tapline_core::Language;

use crate::app::TaplineApp;
use crate::assets::lucide;
use crate::i18n::tr;
use crate::theme::{
    FS_11, FS_12, FS_13, Palette, R_4, R_6, R_PILL, TaplineFont, WEIGHT_MEDIUM, WEIGHT_SEMIBOLD,
};

impl TaplineApp {
    pub(crate) fn render_mobile_page(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.lang();
        let allow_lan = self.backend.proxy_state.config.read().allow_lan;
        let auto_approve = self.backend.proxy_state.is_lan_auto_approve();
        let port = self.backend.current_port();
        let ifaces = self.backend.lan_interfaces.lock().clone();
        let sel_idx = self.mobile_iface_idx.min(ifaces.len().saturating_sub(1));
        let selected_ip = ifaces
            .get(sel_idx)
            .map(|i| i.ip.clone())
            .unwrap_or_else(|| "127.0.0.1".into());
        let cert_url = format!("http://{selected_ip}:{port}/cert");
        let pending_ips = self.backend.proxy_state.pending_lan_ips.read().clone();
        let approved_ips = self.backend.proxy_state.approved_lan_ips_list();

        let ip_copy = selected_ip.clone();
        let port_copy = port.to_string();
        let cert_url_copy = cert_url.clone();

        div()
            .size_full()
            .rounded(p.card_radius)
            .bg(p.surface)
            .border_1()
            .border_color(p.stroke)
            .flex()
            .overflow_hidden()
            // Left Fixed Control & Device Management Rail (264px)
            .child(
                div()
                    .id("mobile-left-scroll")
                    .w(px(264.0))
                    .flex_shrink_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p(px(14.0))
                    .bg(p.surface_raised)
                    .border_r_1()
                    .border_color(p.stroke)
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    // 1. LAN Capture Master Card
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(p.control_radius)
                            .bg(p.surface)
                            .border_1()
                            .border_color(if allow_lan {
                                p.success.opacity(0.45)
                            } else {
                                p.stroke
                            })
                            .flex()
                            .flex_col()
                            .gap(px(9.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(FS_12)
                                            .font_weight(WEIGHT_SEMIBOLD)
                                            .text_color(p.ink)
                                            .child(tr(lang, "局域网接入", "LAN Access")),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(R_PILL)
                                            .bg(if allow_lan { p.success_soft } else { p.control })
                                            .text_size(px(10.0))
                                            .font_weight(WEIGHT_SEMIBOLD)
                                            .text_color(if allow_lan { p.success } else { p.ink_3 })
                                            .child(if allow_lan {
                                                tr(lang, "已开启", "ON")
                                            } else {
                                                tr(lang, "已关闭", "OFF")
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(FS_11)
                                    .text_color(p.ink_3)
                                    .child(if allow_lan {
                                        match lang {
                                            Language::ZhCn => format!("正在监听 0.0.0.0:{port}，同 Wi-Fi 手机可接入"),
                                            Language::EnUs => format!("Listening on 0.0.0.0:{port} for LAN devices"),
                                        }
                                    } else {
                                        tr(
                                            lang,
                                            "默认仅监听本机 127.0.0.1。开启后手机即可连接电脑代理。",
                                            "Localhost-only by default. Enable to accept mobile connections.",
                                        )
                                        .to_string()
                                    }),
                            )
                            .child(
                                div()
                                    .id("mobile-toggle-lan")
                                    .h(px(30.0))
                                    .w_full()
                                    .rounded(p.control_radius)
                                    .cursor_pointer()
                                    .bg(if allow_lan { p.control } else { p.accent })
                                    .border_1()
                                    .border_color(if allow_lan { p.stroke_strong } else { p.accent })
                                    .hover(|s| s.opacity(0.9))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.0))
                                    .text_size(FS_12)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(if allow_lan { p.ink } else { p.on_accent })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let l = this.lang();
                                        let next = !this.backend.proxy_state.config.read().allow_lan;
                                        let cur_port = this.backend.current_port();
                                        match this.backend.restart_proxy_on_port(cur_port, next) {
                                            Ok(p) => this.show_toast(
                                                if next {
                                                    match l {
                                                        Language::ZhCn => format!("已开启局域网抓包监听 0.0.0.0:{p}"),
                                                        Language::EnUs => format!("LAN capture active on 0.0.0.0:{p}"),
                                                    }
                                                } else {
                                                    tr(l, "已关闭局域网监听（恢复仅限本机）", "LAN capture disabled").into()
                                                },
                                                false,
                                                cx,
                                            ),
                                            Err(e) => this.show_toast(format!("{e}"), true, cx),
                                        }
                                    }))
                                    .child(lucide("wifi").xsmall())
                                    .child(if allow_lan {
                                        tr(lang, "关闭局域网监听", "Disable LAN Mode")
                                    } else {
                                        tr(lang, "开启手机局域网抓包", "Enable Mobile Capture")
                                    }),
                            )
                            .child(
                                div()
                                    .id("mobile-auto-approve")
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(R_4)
                                    .cursor_pointer()
                                    .bg(if auto_approve { p.row_selected } else { p.control })
                                    .border_1()
                                    .border_color(if auto_approve { p.accent.opacity(0.45) } else { p.stroke })
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(FS_11)
                                    .text_color(if auto_approve { p.accent } else { p.ink_2 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let next = !this.backend.proxy_state.is_lan_auto_approve();
                                        this.backend.proxy_state.set_lan_auto_approve(next);
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .size(px(6.0))
                                            .rounded_full()
                                            .bg(if auto_approve { p.accent } else { p.ink_3 }),
                                    )
                                    .child(tr(lang, "自动放行局域网新设备", "Auto-approve LAN devices")),
                            ),
                    )
                    // 2. Network Interface Selector (filters out Clash 198.18.* Fake-IP)
                    .child(
                        div()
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
                                            .child(tr(lang, "选择电脑局域网网卡", "NETWORK ADAPTER")),
                                    )
                                    .child(
                                        div()
                                            .id("mobile-refresh-nic")
                                            .cursor_pointer()
                                            .text_size(px(10.5))
                                            .text_color(p.accent)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.backend.refresh_lan_interfaces();
                                                this.mobile_iface_idx = 0;
                                                cx.notify();
                                            }))
                                            .child(tr(lang, "刷新", "Refresh")),
                                    ),
                            )
                            .children(ifaces.iter().enumerate().map(|(ix, nic)| {
                                let active = ix == sel_idx;
                                div()
                                    .id(("nic-item", ix))
                                    .px(px(9.0))
                                    .py(px(6.0))
                                    .rounded(p.control_radius)
                                    .cursor_pointer()
                                    .bg(if active { p.row_selected } else { p.surface })
                                    .border_1()
                                    .border_color(if active { p.accent.opacity(0.5) } else { p.stroke })
                                    .hover(|s| s.bg(if active { p.row_selected } else { p.row_hover }))
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.5))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.mobile_iface_idx = ix;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .mono_text()
                                                    .text_size(FS_12)
                                                    .font_weight(WEIGHT_SEMIBOLD)
                                                    .text_color(if active { p.accent } else { p.ink })
                                                    .child(nic.ip.clone()),
                                            )
                                            .when(nic.is_virtual, |el| {
                                                el.child(
                                                    div()
                                                        .px(px(4.0))
                                                        .rounded(px(3.0))
                                                        .bg(p.control)
                                                        .text_size(px(9.5))
                                                        .text_color(p.ink_3)
                                                        .child(tr(lang, "虚拟", "Virtual")),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(10.5))
                                            .text_color(p.ink_3)
                                            .child(nic.name.clone()),
                                    )
                            })),
                    )
                    // 3. Windows Firewall Quick Rule (Reversible!)
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(p.control_radius)
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.stroke)
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .child(
                                div()
                                    .text_size(FS_11)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink_2)
                                    .child(tr(lang, "Windows 防火墙端口放行", "Windows Firewall")),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.ink_3)
                                    .child(tr(
                                        lang,
                                        "手机连不上代理或扫不开二维码时，点此放行当前端口入站。",
                                        "If your phone cannot reach the proxy, allow inbound TCP on this port.",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("mobile-fw-allow")
                                            .flex_1()
                                            .h(px(26.0))
                                            .rounded(R_4)
                                            .cursor_pointer()
                                            .bg(p.control)
                                            .border_1()
                                            .border_color(p.stroke_strong)
                                            .hover(|s| s.bg(p.control_hover))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(4.0))
                                            .text_size(FS_11)
                                            .text_color(p.ink)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let l = this.lang();
                                                match this.backend.allow_firewall_for_current_port() {
                                                    Ok(()) => this.show_toast(
                                                        tr(l, "已请求管理员添加防火墙放行规则", "Requested UAC firewall allow rule"),
                                                        false,
                                                        cx,
                                                    ),
                                                    Err(e) => this.show_toast(format!("{e}"), true, cx),
                                                }
                                            }))
                                            .child(lucide("shield-check").xsmall())
                                            .child(format!("{} :{port}", tr(lang, "放行", "Allow"))),
                                    )
                                    .child(
                                        div()
                                            .id("mobile-fw-remove")
                                            .h(px(26.0))
                                            .px(px(8.0))
                                            .rounded(R_4)
                                            .cursor_pointer()
                                            .bg(p.control)
                                            .border_1()
                                            .border_color(p.stroke)
                                            .hover(|s| s.bg(p.control_hover))
                                            .flex()
                                            .items_center()
                                            .text_size(FS_11)
                                            .text_color(p.ink_3)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let l = this.lang();
                                                match this.backend.remove_firewall_for_current_port() {
                                                    Ok(()) => this.show_toast(
                                                        tr(l, "已请求移除防火墙放行规则", "Requested firewall rule removal"),
                                                        false,
                                                        cx,
                                                    ),
                                                    Err(e) => this.show_toast(format!("{e}"), true, cx),
                                                }
                                            }))
                                            .child(tr(lang, "移除", "Remove")),
                                    ),
                            ),
                    )
                    // 4. Connected & Pending LAN Devices
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(FS_11)
                                    .font_weight(WEIGHT_SEMIBOLD)
                                    .text_color(p.ink_3)
                                    .child(format!(
                                        "{} ({})",
                                        tr(lang, "接入设备管理", "LAN DEVICES"),
                                        approved_ips.len() + pending_ips.len()
                                    )),
                            )
                            .when(pending_ips.is_empty() && approved_ips.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(FS_11)
                                        .text_color(p.ink_3)
                                        .child(tr(lang, "暂无局域网设备接入。", "No LAN devices connected yet.")),
                                )
                            })
                            .children(pending_ips.into_iter().enumerate().map(|(ix, ip)| {
                                let ip_ok = ip.clone();
                                let ip_no = ip.clone();
                                div()
                                    .id(("pend-dev", ix))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(R_4)
                                    .bg(p.warning_soft)
                                    .border_1()
                                    .border_color(p.warning.opacity(0.4))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .mono_text()
                                            .text_size(FS_11)
                                            .text_color(p.ink)
                                            .child(ip),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .id(("pend-ok", ix))
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(R_4)
                                                    .cursor_pointer()
                                                    .bg(p.accent)
                                                    .text_size(px(10.5))
                                                    .font_weight(WEIGHT_SEMIBOLD)
                                                    .text_color(p.on_accent)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.backend.proxy_state.approve_lan_ip(&ip_ok);
                                                        cx.notify();
                                                    }))
                                                    .child(tr(lang, "允许", "Allow")),
                                            )
                                            .child(
                                                div()
                                                    .id(("pend-no", ix))
                                                    .px(px(5.0))
                                                    .py(px(2.0))
                                                    .rounded(R_4)
                                                    .cursor_pointer()
                                                    .bg(p.control)
                                                    .text_size(px(10.5))
                                                    .text_color(p.ink_2)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.backend.proxy_state.reject_pending_lan_ip(&ip_no);
                                                        cx.notify();
                                                    }))
                                                    .child("×"),
                                            ),
                                    )
                            }))
                            .children(approved_ips.into_iter().enumerate().map(|(ix, ip)| {
                                let ip_rev = ip.clone();
                                div()
                                    .id(("app-dev", ix))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(R_4)
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(div().size(px(6.0)).rounded_full().bg(p.success))
                                            .child(div().mono_text().text_size(FS_11).text_color(p.ink).child(ip)),
                                    )
                                    .child(
                                        div()
                                            .id(("rev-dev", ix))
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(R_4)
                                            .cursor_pointer()
                                            .bg(p.control)
                                            .hover(|s| s.bg(p.danger_soft))
                                            .text_size(px(10.5))
                                            .text_color(p.danger)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let l = this.lang();
                                                this.backend.proxy_state.revoke_lan_ip(&ip_rev);
                                                this.show_toast(tr(l, "已撤销该设备抓包权限", "Revoked device access"), false, cx);
                                            }))
                                            .child(tr(lang, "撤销", "Revoke")),
                                    )
                            })),
                    ),
            )
            // Right Spacious Mobile Setup & QR Code Workspace
            .child(
                div()
                    .id("mobile-right-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px(px(28.0))
                    .py(px(22.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(860.0))
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(20.0))
                                            .font_weight(WEIGHT_SEMIBOLD)
                                            .text_color(p.ink)
                                            .child(tr(lang, "手机扫码抓包（iOS / Android）", "Mobile Capture (iOS / Android)")),
                                    )
                                    .child(
                                        div()
                                            .text_size(FS_12)
                                            .text_color(p.ink_3)
                                            .child(tr(
                                                lang,
                                                "类似 Fiddler / Charles 手机抓包：确保手机与电脑连在同一个 Wi-Fi，扫码即可直接打开证书安装页。",
                                                "Connect your phone to the same Wi-Fi, set the manual proxy below, and scan the QR code to install the HTTPS CA.",
                                            )),
                                    ),
                            )
                            // Hero Card: Live QR Code + Connection Parameters
                            .child(
                                div()
                                    .p(px(18.0))
                                    .rounded(p.card_radius)
                                    .bg(p.surface_raised)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .flex()
                                    .items_center()
                                    .gap(px(22.0))
                                    // Crisp Native GPU QR Code with white quiet zone
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(px(7.0))
                                            .child(render_qr_code(&cert_url, 168.0))
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(if allow_lan { p.success } else { p.warning })
                                                    .child(if allow_lan {
                                                        tr(lang, "手机扫码下载 HTTPS 证书", "Scan to download CA cert")
                                                    } else {
                                                        tr(lang, "请先在左侧开启局域网监听", "Enable LAN mode on left first")
                                                    }),
                                            ),
                                    )
                                    // Connection Info Rows with 1-click Copy
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.0))
                                            .child(mobile_param_row(
                                                "copy-mob-ip",
                                                tr(lang, "Wi-Fi 代理服务器 (IP)", "Proxy Host (IP)"),
                                                &selected_ip,
                                                p,
                                                cx.listener(move |this, _, _, cx| {
                                                    let l = this.lang();
                                                    cx.write_to_clipboard(ClipboardItem::new_string(ip_copy.clone()));
                                                    this.show_toast(tr(l, "已复制局域网 IP", "Copied LAN IP"), false, cx);
                                                }),
                                            ))
                                            .child(mobile_param_row(
                                                "copy-mob-port",
                                                tr(lang, "代理端口 (Port)", "Proxy Port"),
                                                &port.to_string(),
                                                p,
                                                cx.listener(move |this, _, _, cx| {
                                                    let l = this.lang();
                                                    cx.write_to_clipboard(ClipboardItem::new_string(port_copy.clone()));
                                                    this.show_toast(tr(l, "已复制代理端口", "Copied port"), false, cx);
                                                }),
                                            ))
                                            .child(mobile_param_row(
                                                "copy-mob-url",
                                                tr(lang, "证书下载直达地址（也可访问 http://tapline.cert）", "Cert Portal URL (or http://tapline.cert)"),
                                                &cert_url,
                                                p,
                                                cx.listener(move |this, _, _, cx| {
                                                    let l = this.lang();
                                                    cx.write_to_clipboard(ClipboardItem::new_string(cert_url_copy.clone()));
                                                    this.show_toast(tr(l, "已复制证书下载页地址", "Copied cert portal URL"), false, cx);
                                                }),
                                            )),
                                    ),
                            )
                            // Step-by-step Platform Guide Card (iOS / Android tabs)
                            .child(
                                div()
                                    .p(px(16.0))
                                    .rounded(p.card_radius)
                                    .bg(p.surface_raised)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(FS_13)
                                                    .font_weight(WEIGHT_SEMIBOLD)
                                                    .text_color(p.ink)
                                                    .child(tr(lang, "配置向导（3 步完成抓包）", "3-Step Setup Guide")),
                                            )
                                            .child(
                                                div()
                                                    .p(px(2.0))
                                                    .rounded(p.control_radius)
                                                    .bg(p.surface)
                                                    .border_1()
                                                    .border_color(p.stroke)
                                                    .flex()
                                                    .gap(px(3.0))
                                                    .child(os_tab_pill(
                                                        "mob-os-ios",
                                                        "iOS / iPadOS",
                                                        self.mobile_os_tab == 0,
                                                        p,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.mobile_os_tab = 0;
                                                            cx.notify();
                                                        }),
                                                    ))
                                                    .child(os_tab_pill(
                                                        "mob-os-android",
                                                        "Android",
                                                        self.mobile_os_tab == 1,
                                                        p,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.mobile_os_tab = 1;
                                                            cx.notify();
                                                        }),
                                                    )),
                                            ),
                                    )
                                    .child(if self.mobile_os_tab == 0 {
                                        render_ios_steps(lang, &selected_ip, port, p).into_any_element()
                                    } else {
                                        render_android_steps(lang, &selected_ip, port, p).into_any_element()
                                    }),
                            ),
                    ),
            )
    }
}

/// Renders a crisp, camera-scannable QR Code natively with GPUI primitives
/// inside a standard white quiet-zone container.
fn render_qr_code(data: &str, inner_size_px: f32) -> impl IntoElement {
    let Ok(code) = QrCode::new(data.as_bytes()) else {
        return div()
            .size(px(inner_size_px + 20.0))
            .rounded(R_6)
            .bg(rgb(0xffffff))
            .flex()
            .items_center()
            .justify_center()
            .text_size(FS_11)
            .text_color(rgb(0x333333))
            .child("QR Error")
            .into_any_element();
    };

    let width = code.width();
    let colors = code.to_colors();
    let cell = (inner_size_px / width as f32).floor().max(3.0);
    let actual = cell * width as f32;

    let rows: Vec<AnyElement> = (0..width)
        .map(|y| {
            let row_cells: Vec<AnyElement> = (0..width)
                .map(|x| {
                    let dark = colors[y * width + x] == QrColor::Dark;
                    div()
                        .w(px(cell))
                        .h(px(cell))
                        .flex_shrink_0()
                        .bg(if dark { rgb(0x111111) } else { rgb(0xffffff) })
                        .into_any_element()
                })
                .collect();
            div()
                .flex()
                .flex_row()
                .h(px(cell))
                .children(row_cells)
                .into_any_element()
        })
        .collect();

    div()
        .p(px(12.0))
        .rounded(px(10.0))
        .bg(rgb(0xffffff))
        .shadow_md()
        .child(
            div()
                .w(px(actual))
                .h(px(actual))
                .flex()
                .flex_col()
                .children(rows),
        )
        .into_any_element()
}

fn mobile_param_row(
    id: &'static str,
    label: &'static str,
    value: &str,
    p: Palette,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(div().text_size(FS_11).text_color(p.ink_3).child(label))
        .child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(R_4)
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
                        .truncate()
                        .mono_text()
                        .text_size(FS_12)
                        .font_weight(WEIGHT_MEDIUM)
                        .text_color(p.ink)
                        .child(value.to_string()),
                )
                .child(
                    div()
                        .id(id)
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(R_4)
                        .cursor_pointer()
                        .bg(p.control)
                        .border_1()
                        .border_color(p.stroke)
                        .hover(|s| s.bg(p.control_hover))
                        .text_size(px(10.5))
                        .text_color(p.ink_2)
                        .on_click(on_copy)
                        .child("复制"),
                ),
        )
}

fn os_tab_pill(
    id: &'static str,
    label: &'static str,
    active: bool,
    p: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(24.0))
        .px(px(10.0))
        .rounded(R_4)
        .cursor_pointer()
        .bg(if active {
            p.row_selected
        } else {
            gpui_kit::transparent_black()
        })
        .flex()
        .items_center()
        .text_size(FS_11)
        .font_weight(if active { WEIGHT_SEMIBOLD } else { WEIGHT_MEDIUM })
        .text_color(if active { p.accent } else { p.ink_2 })
        .on_click(on_click)
        .child(label)
}

fn step_row(num: &'static str, title: &'static str, desc: String, p: Palette) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap(px(10.0))
        .child(
            div()
                .size(px(22.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(p.row_selected)
                .border_1()
                .border_color(p.accent.opacity(0.45))
                .flex()
                .items_center()
                .justify_center()
                .mono_text()
                .text_size(FS_11)
                .font_weight(WEIGHT_SEMIBOLD)
                .text_color(p.accent)
                .child(num),
        )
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
                        .font_weight(WEIGHT_SEMIBOLD)
                        .text_color(p.ink)
                        .child(title),
                )
                .child(div().text_size(FS_11).text_color(p.ink_2).child(desc)),
        )
}

fn render_ios_steps(lang: Language, ip: &str, port: u16, p: Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(11.0))
        .child(step_row(
            "1",
            tr(lang, "配置手机 Wi-Fi 代理", "Configure Wi-Fi Proxy"),
            match lang {
                Language::ZhCn => format!(
                    "确保 iPhone/iPad 与电脑连在同一个 Wi-Fi，进入「设置 → 无线局域网 → 点右侧 ⓘ → 配置代理 → 手动」，填入服务器 {ip}、端口 {port} 并存储。"
                ),
                Language::EnUs => format!(
                    "On the same Wi-Fi, go to Settings -> Wi-Fi -> (i) -> Configure Proxy -> Manual, set Server {ip} and Port {port}."
                ),
            },
            p,
        ))
        .child(step_row(
            "2",
            tr(lang, "扫码下载并安装描述文件", "Scan QR & Install Profile"),
            match lang {
                Language::ZhCn => {
                    "用 Safari 扫描上方二维码（或直接访问 http://tapline.cert），点击「下载 iOS 证书」，弹窗点「允许」后前往「设置 → 已下载描述文件」完成安装。".into()
                }
                Language::EnUs => {
                    "Scan the QR code with Camera/Safari (or open http://tapline.cert), download the iOS profile, then install it in Settings -> Profile Downloaded.".into()
                }
            },
            p,
        ))
        .child(step_row(
            "3",
            tr(lang, "开启根证书完全信任（最关键一步！）", "Enable Full Certificate Trust (Required)"),
            match lang {
                Language::ZhCn => {
                    "打开「设置 → 通用 → 关于本机 → 证书信任设置」，打开「Tapline Root CA」开关。然后打开任意网页，在左侧点击「允许接入」即可开始实时抓包。".into()
                }
                Language::EnUs => {
                    "Go to Settings -> General -> About -> Certificate Trust Settings and toggle ON full trust for Tapline Root CA. Then approve your device on the left.".into()
                }
            },
            p,
        ))
}

fn render_android_steps(lang: Language, ip: &str, port: u16, p: Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(11.0))
        .child(step_row(
            "1",
            tr(lang, "配置手机 Wi-Fi 手动代理", "Configure Wi-Fi Manual Proxy"),
            match lang {
                Language::ZhCn => format!(
                    "手机与电脑连在同一 Wi-Fi，进入该 Wi-Fi 详情 → 修改网络/高级选项 → 代理选「手动」，主机名填 {ip}，端口填 {port} 并保存。"
                ),
                Language::EnUs => format!(
                    "On the same Wi-Fi, open Wi-Fi details -> Proxy -> Manual, set Hostname {ip} and Port {port}, then save."
                ),
            },
            p,
        ))
        .child(step_row(
            "2",
            tr(lang, "扫码下载并安装 CA 证书", "Download & Install CA Certificate"),
            match lang {
                Language::ZhCn => {
                    "用手机浏览器扫码（或访问 http://tapline.cert）下载 Android 证书 (.crt)；然后进入「设置 → 安全 → 加密与凭据 → 安装证书 → CA 证书」（可在设置顶部直接搜“安装证书”）选择刚下载的文件。".into()
                }
                Language::EnUs => {
                    "Scan the QR code (or open http://tapline.cert) to download Tapline-Root-CA.crt, then install it via Settings -> Security -> Encryption & credentials -> Install a certificate -> CA certificate.".into()
                }
            },
            p,
        ))
        .child(step_row(
            "3",
            tr(lang, "电脑端放行设备即可抓包", "Approve Device & Start Capturing"),
            match lang {
                Language::ZhCn => {
                    "在手机浏览器访问任意网页，电脑端左侧「接入设备管理」会出现手机 IP，点「允许」即可实时看到手机的所有 HTTP/HTTPS 请求。".into()
                }
                Language::EnUs => {
                    "Open any webpage on your phone, then click Allow next to your phone's IP under LAN Devices on the left.".into()
                }
            },
            p,
        ))
        .child(
            div()
                .p(px(10.0))
                .rounded(R_4)
                .bg(p.warning_soft)
                .border_1()
                .border_color(p.warning.opacity(0.35))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .text_size(FS_11)
                .text_color(p.warning)
                .child(tr(
                    lang,
                    "排查提示（常见坑）：手机上若开着 Clash / v2rayNG / 小火箭等 VPN 代理软件，请先关闭手机端 VPN（VPN 会接管流量导致 Wi-Fi 手动代理不生效；关闭后手机会自动复用电脑端的上游代理访问外网）。",
                    "Troubleshooting: Turn OFF any VPN / proxy app on your phone (it overrides Wi-Fi manual proxy; Tapline will chain through your PC's upstream proxy automatically).",
                ))
                .child(tr(
                    lang,
                    "Android 7+ 说明：手机浏览器和自研 Debug 包可直接解密 HTTPS；部分第三方正式版 App 默认仅信任系统根证书，未 Root 设备可能报证书拒收。",
                    "Android 7+ Note: Mobile browsers and debug apps trust user CAs directly; most third-party release apps ignore user CAs unless rooted.",
                )),
        )
}
