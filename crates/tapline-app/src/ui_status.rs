use gpui_kit::component::Sizable as _;
use gpui_kit::*;
use tapline_core::body::format_bytes;

use crate::app::TaplineApp;
use crate::assets::lucide;
use crate::i18n::{theme_preset_name, tr};
use crate::theme::{FS_11, Palette, STATUS_BAR_H, TaplineFont, effective_preset};

impl TaplineApp {
    pub(crate) fn render_status_bar(&self, p: Palette, _cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let port = self.backend.current_port();
        let allow_lan = self.backend.proxy_state.config.read().allow_lan;
        let listen_label = if allow_lan {
            format!("0.0.0.0:{port} (LAN)")
        } else {
            format!("127.0.0.1:{port}")
        };

        let stats = &self.cached_stats;
        let shown = self.cached_records.len();
        let total = stats.total_in_session;
        let errors = stats.total_errors;
        let active = stats.active_connections;
        let spilled = format_bytes(stats.spilled_bytes as usize);
        let history: Vec<f32> = self.backend.throughput_kbps.lock().iter().copied().collect();
        let latest_kbps = history.last().copied().unwrap_or(0.0);
        let speed_label = if latest_kbps >= 1024.0 {
            format!("{:.1} MB/s", latest_kbps / 1024.0)
        } else {
            format!("{:.0} KB/s", latest_kbps)
        };
        let mcp_info = {
            let cfg = self.backend.proxy_state.config.read();
            if self.backend.is_mcp_running() {
                format!("MCP :{}", cfg.mcp.port)
            } else {
                tr(lang, "MCP 已关闭", "MCP Off").to_string()
            }
        };
        let theme_label = theme_preset_name(lang, effective_preset(&self.appearance));

        let spark_color = p.accent;
        let spark_fill = p.accent.opacity(0.18);

        div()
            .h(STATUS_BAR_H)
            .w_full()
            .flex_shrink_0()
            .px(px(12.0))
            .bg(p.canvas)
            .border_t_1()
            .border_color(p.stroke)
            .flex()
            .items_center()
            .justify_between()
            .text_size(FS_11)
            .text_color(p.ink_2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .mono_text()
                            .child(lucide("radio").xsmall().text_color(p.success))
                            .child(listen_label),
                    )
                    .child(format!("{}: {active}", tr(lang, "活跃连接", "Active")))
                    .child(format!("{}: {shown} / {total}", tr(lang, "显示", "Shown")))
                    .child(
                        div()
                            .text_color(if errors > 0 { p.danger } else { p.ink_3 })
                            .child(format!("{}: {errors}", tr(lang, "错误", "Errors"))),
                    )
                    .child(
                        div()
                            .text_color(p.ink_3)
                            .child(format!("{}: {spilled}", tr(lang, "磁盘缓冲", "Spill"))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(div().text_color(p.ink_3).child(theme_label))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        paint_sparkline(
                                            bounds,
                                            &history,
                                            spark_color,
                                            spark_fill,
                                            window,
                                        );
                                    },
                                )
                                .w(px(76.0))
                                .h(px(14.0)),
                            )
                            .child(div().mono_text().text_color(p.ink_2).child(speed_label)),
                    )
                    .child(div().mono_text().text_color(p.ink_3).child(mcp_info)),
            )
    }
}

fn paint_sparkline(
    bounds: Bounds<Pixels>,
    samples: &[f32],
    stroke: Hsla,
    fill_col: Hsla,
    window: &mut Window,
) {
    if samples.len() < 2 {
        return;
    }
    let max_val = samples
        .iter()
        .copied()
        .fold(16.0_f32, |acc, v| acc.max(v));
    let w = f32::from(bounds.size.width).max(1.0);
    let h = f32::from(bounds.size.height).max(1.0);
    let left = f32::from(bounds.origin.x);
    let bottom = f32::from(bounds.origin.y) + h;
    let step = w / (samples.len() - 1) as f32;

    let mut line = PathBuilder::stroke(px(1.25));
    let mut area = PathBuilder::fill();

    for (idx, &v) in samples.iter().enumerate() {
        let x = left + idx as f32 * step;
        let norm = (v / max_val).clamp(0.0, 1.0);
        let y = bottom - 1.0 - norm * (h - 2.0);
        if idx == 0 {
            line.move_to(point(px(x), px(y)));
            area.move_to(point(px(x), px(bottom)));
            area.line_to(point(px(x), px(y)));
        } else {
            line.line_to(point(px(x), px(y)));
            area.line_to(point(px(x), px(y)));
        }
    }
    area.line_to(point(px(left + w), px(bottom)));
    area.close();

    if let Ok(path) = area.build() {
        window.paint_path(path, fill_col);
    }
    if let Ok(path) = line.build() {
        window.paint_path(path, stroke);
    }
}
