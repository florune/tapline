use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tapline_core::body::decode_body;
use tapline_core::*;
use tapline_proxy::{PendingBreakpoint, ReplayRequest};

use crate::i18n::tr;
use crate::state::BackendState;
use crate::theme::{Palette, TaplineFont, apply_appearance, effective_preset};

actions!(
    tapline,
    [
        FocusFilter,
        OpenSearch,
        ClearTraffic,
        RepeatSelected,
        ToggleLayout,
        ToggleTheme,
        CloseDrawer,
        ToggleSidebar,
        SelectPrev,
        SelectNext,
    ]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("/", FocusFilter, Some("TaplineWorkspace")),
        KeyBinding::new("ctrl-f", FocusFilter, Some("TaplineWorkspace")),
        KeyBinding::new("ctrl-shift-f", OpenSearch, Some("TaplineWorkspace")),
        KeyBinding::new("ctrl-k", OpenSearch, Some("TaplineWorkspace")),
        KeyBinding::new("ctrl-l", ClearTraffic, Some("TaplineWorkspace")),
        KeyBinding::new("ctrl-r", RepeatSelected, Some("TaplineWorkspace")),
        KeyBinding::new("ctrl-b", ToggleSidebar, Some("TaplineWorkspace")),
        KeyBinding::new("up", SelectPrev, Some("TaplineWorkspace")),
        KeyBinding::new("down", SelectNext, Some("TaplineWorkspace")),
        KeyBinding::new("escape", CloseDrawer, Some("TaplineWorkspace")),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SidebarMode {
    Apps,
    Domains,
    Starred,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InspectorSide {
    Request,
    Response,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Headers,
    Body,
    AiSse,
    WsFrames,
    Timing,
    Overview,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BodyViewMode {
    Pretty,
    Raw,
    Hex,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RuleTab {
    MapLocal,
    MapRemote,
    Rewrite,
    Breakpoints,
    Block,
    Throttle,
    SslBypass,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Proxy,
    Certificate,
    Appearance,
    Mcp,
    General,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CodecMode {
    Base64Decode,
    Base64Encode,
    UrlDecode,
    UrlEncode,
    UnicodeUnescape,
    Timestamp,
    JwtDecode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CodeExportLang {
    Curl,
    Fetch,
    Go,
    Python,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MainPage {
    Traffic,
    Rules,
    Mobile,
    Search,
    Codec,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActiveDrawer {
    None,
    EditReplay,
    Diff,
    CodeExport,
}

pub struct TaplineApp {
    pub backend: Arc<BackendState>,
    pub appearance: AppearanceConfig,
    pub page: MainPage,
    pub layout: LayoutMode,
    pub sidebar_visible: bool,
    pub sidebar_mode: SidebarMode,
    pub focus_handle: FocusHandle,

    // Filters & selection
    pub filter_input: Entity<InputState>,
    pub filter_query: FilterQuery,
    pub filter_builder_open: bool,
    pub filter_field_idx: usize,
    pub filter_negated: bool,
    pub filter_val_input: Entity<InputState>,
    pub quick_filter: QuickFilter,
    pub selected_app: Option<String>,
    pub selected_host: Option<String>,
    pub selected_id: Option<RecordId>,
    pub compare_id: Option<RecordId>,
    pub auto_scroll: bool,
    pub list_scroll: UniformListScrollHandle,

    // Cached snapshot for 120fps rendering
    pub last_store_version: u64,
    pub cached_records: Vec<TrafficRecord>,
    pub cached_apps: Vec<ProcessSummary>,
    pub cached_domains: Vec<DomainNode>,
    pub cached_sessions: Vec<SessionInfo>,
    pub cached_stats: TrafficStats,
    pub cached_breakpoints: Vec<PendingBreakpoint>,

    // Inspector state
    pub inspector_side: InspectorSide,
    pub inspector_tab: InspectorTab,
    pub body_view_mode: BodyViewMode,
    pub url_expanded: bool,
    pub url_decoded: bool,
    pub url_params_open: bool,
    pub note_input: Entity<InputState>,
    pub last_note_record_id: Option<RecordId>,

    // Inline Breakpoint editor state
    pub active_bp_id: Option<u64>,
    pub bp_status_input: Entity<InputState>,
    pub bp_body_input: Entity<TextareaState>,

    // Active drawer & drawer inputs
    pub drawer: ActiveDrawer,
    pub settings_section: SettingsSection,
    pub rule_tab: RuleTab,
    pub rule_name_input: Entity<InputState>,
    pub rule_pattern_input: Entity<InputState>,
    pub rule_method_input: Entity<InputState>,
    pub rule_exclude_input: Entity<InputState>,
    pub rule_target_input: Entity<InputState>,
    pub rule_extra_input: Entity<InputState>,
    pub rewrite_target: RewriteTarget,
    pub rewrite_action_kind: usize,
    pub rule_bp_phase: BreakpointPhase,

    // Edit & Replay state
    pub replay_method: String,
    pub replay_source_id: Option<RecordId>,
    pub replay_url_input: Entity<InputState>,
    pub replay_headers_input: Entity<TextareaState>,
    pub replay_body_input: Entity<TextareaState>,
    pub external_edit_file: Option<PathBuf>,

    // Global Search state
    pub search_input: Entity<InputState>,
    pub search_regex: bool,
    pub search_case: bool,
    pub search_results: Vec<SearchMatch>,

    // Quick Codec state
    pub codec_mode: CodecMode,
    pub codec_input: Entity<TextareaState>,

    // Code Export state
    pub code_lang: CodeExportLang,

    // Settings inputs
    pub settings_port_input: Entity<InputState>,
    pub settings_upstream_host: Entity<InputState>,
    pub settings_upstream_port: Entity<InputState>,
    pub settings_upstream_user: Entity<InputState>,
    pub settings_upstream_pass: Entity<InputState>,
    pub settings_custom_col: Entity<InputState>,
    pub settings_ring_limit: Entity<InputState>,
    pub settings_mcp_port: Entity<InputState>,
    pub settings_editor_input: Entity<InputState>,

    // Mobile capture state
    pub mobile_iface_idx: usize,
    pub mobile_os_tab: usize,

    // Toast notification
    pub toast: Option<(String, bool, Instant)>,
}

impl TaplineApp {
    pub fn lang(&self) -> Language {
        self.appearance.language
    }

    pub fn new(
        backend: Arc<BackendState>,
        appearance: AppearanceConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let cfg = backend.proxy_state.config.read().clone();
        let lang = appearance.language;
        let focus_handle = cx.focus_handle();

        let filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "搜索接口、域名、GET/POST、状态码、应用名...   (Ctrl+F)",
                "Search URL, domain, GET/POST, status, app...   (Ctrl+F)",
            ))
        });
        let note_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "为当前请求添加排查备注...",
                "Add a note for this request...",
            ))
        });
        let bp_status_input = cx.new(|cx| InputState::new(window, cx).placeholder("200"));
        let bp_body_input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Body..."));

        let rule_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "规则名称（如：Mock 用户信息）",
                "Rule name (e.g. Mock Profile)",
            ))
        });
        let rule_pattern_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "例如 *api.example.com/v1/*（支持多个，用逗号分隔）",
                "e.g. *api.example.com/v1/* (comma-separated)",
            ))
        });
        let rule_method_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "留空=全部；支持 GET,POST 或 !OPTIONS（排除）",
                "Empty=all; supports GET,POST or !OPTIONS",
            ))
        });
        let rule_exclude_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "可选排除路径，如 */health*, *.png, *.css",
                "Optional exclude patterns, e.g. */health*, *.png",
            ))
        });
        let filter_val_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "输入匹配值（例如 api.github.com / 500 / POST / png,jpg）",
                "Enter value (e.g. api.github.com / 500 / POST / png,jpg)",
            ))
        });
        let rule_target_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "按上方字段提示填写（可点上方场景模板一键填入）",
                "Fill per label above (or click a template)",
            ))
        });
        let rule_extra_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "可选值（按上方字段提示填写）",
                "Optional value",
            ))
        });

        let replay_url_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://..."));
        let replay_headers_input =
            cx.new(|cx| TextareaState::new(window, cx).placeholder("Header: Value"));
        let replay_body_input =
            cx.new(|cx| TextareaState::new(window, cx).placeholder("Request body..."));

        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                lang,
                "跨全部请求 URL、请求头、响应正文全文搜索...",
                "Search across all URLs, headers, and bodies...",
            ))
        });
        let codec_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(tr(
                lang,
                "粘贴 Base64、URL 编码、\\uXXXX、时间戳或 JWT...",
                "Paste Base64, URL-encoded text, \\uXXXX, timestamp, or JWT...",
            ))
        });

        let settings_port_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("8899");
            s.set_value(backend.current_port().to_string(), window, cx);
            s
        });
        let settings_upstream_host = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("127.0.0.1");
            s.set_value(cfg.upstream.host.clone(), window, cx);
            s
        });
        let settings_upstream_port = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("7890");
            s.set_value(cfg.upstream.port.to_string(), window, cx);
            s
        });
        let settings_upstream_user = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(tr(lang, "用户名（可选）", "Username (optional)"));
            s.set_value(cfg.upstream.username.clone(), window, cx);
            s
        });
        let settings_upstream_pass = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(tr(lang, "密码（可选）", "Password (optional)"));
            s.set_value(cfg.upstream.password.clone(), window, cx);
            s
        });
        let settings_custom_col = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(tr(lang, "例如 X-Trace-Id", "e.g. X-Trace-Id"));
            if let Some(col) = &cfg.custom_header_column {
                s.set_value(col.clone(), window, cx);
            }
            s
        });
        let settings_ring_limit = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("5000");
            s.set_value(cfg.ring_buffer_limit.to_string(), window, cx);
            s
        });
        let settings_mcp_port = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("19090");
            s.set_value(cfg.mcp.port.to_string(), window, cx);
            s
        });
        let settings_editor_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("code / zed / notepad");
            s.set_value(cfg.external_editor.clone(), window, cx);
            s
        });

        cx.subscribe_in(&filter_input, window, |this, state, ev, _w, cx| {
            if matches!(ev, InputEvent::Change) {
                let raw = state.read(cx).value().to_string();
                this.filter_query = FilterQuery::parse(&raw);
                this.refresh_filtered_view(cx);
            }
        })
        .detach();

        cx.subscribe_in(&search_input, window, |this, state, ev, _w, cx| {
            if matches!(ev, InputEvent::Change | InputEvent::PressEnter { .. }) {
                let q = state.read(cx).value().to_string();
                this.run_global_search(&q);
                cx.notify();
            }
        })
        .detach();

        let (initial_page, initial_settings_section) =
            match std::env::var("TAPLINE_START_PAGE").ok().as_deref() {
                Some("rules") => (MainPage::Rules, SettingsSection::Proxy),
                Some("mobile") => (MainPage::Mobile, SettingsSection::Proxy),
                Some("search") => (MainPage::Search, SettingsSection::Proxy),
                Some("codec") => (MainPage::Codec, SettingsSection::Proxy),
                Some("settings") => (MainPage::Settings, SettingsSection::Proxy),
                Some("mcp") => (MainPage::Settings, SettingsSection::Mcp),
                _ => (MainPage::Traffic, SettingsSection::Proxy),
            };

        let mut app = Self {
            backend: backend.clone(),
            appearance,
            page: initial_page,
            layout: cfg.layout,
            sidebar_visible: true,
            sidebar_mode: SidebarMode::Apps,
            focus_handle,
            filter_input,
            filter_query: FilterQuery::default(),
            filter_builder_open: false,
            filter_field_idx: 0,
            filter_negated: false,
            filter_val_input,
            quick_filter: QuickFilter::All,
            selected_app: None,
            selected_host: None,
            selected_id: None,
            compare_id: None,
            auto_scroll: true,
            list_scroll: UniformListScrollHandle::new(),
            last_store_version: 0,
            cached_records: Vec::new(),
            cached_apps: Vec::new(),
            cached_domains: Vec::new(),
            cached_sessions: Vec::new(),
            cached_stats: TrafficStats::default(),
            cached_breakpoints: Vec::new(),
            inspector_side: InspectorSide::Response,
            inspector_tab: InspectorTab::Body,
            body_view_mode: BodyViewMode::Pretty,
            url_expanded: false,
            url_decoded: false,
            url_params_open: false,
            note_input,
            last_note_record_id: None,
            active_bp_id: None,
            bp_status_input,
            bp_body_input,
            drawer: ActiveDrawer::None,
            settings_section: initial_settings_section,
            rule_tab: RuleTab::MapLocal,
            rule_name_input,
            rule_pattern_input,
            rule_method_input,
            rule_exclude_input,
            rule_target_input,
            rule_extra_input,
            rewrite_target: RewriteTarget::Response,
            rewrite_action_kind: 0,
            rule_bp_phase: BreakpointPhase::Both,
            replay_method: "GET".into(),
            replay_source_id: None,
            replay_url_input,
            replay_headers_input,
            replay_body_input,
            external_edit_file: None,
            search_input,
            search_regex: false,
            search_case: false,
            search_results: Vec::new(),
            codec_mode: CodecMode::Base64Decode,
            codec_input,
            code_lang: CodeExportLang::Curl,
            settings_port_input,
            settings_upstream_host,
            settings_upstream_port,
            settings_upstream_user,
            settings_upstream_pass,
            settings_custom_col,
            settings_ring_limit,
            settings_mcp_port,
            settings_editor_input,
            mobile_iface_idx: 0,
            mobile_os_tab: 0,
            toast: None,
        };
        app.refresh_all_snapshots(cx);

        // Drive live UI refresh from our multi-threaded Tokio runtime via an executor-agnostic
        // mpsc channel, calling BOTH `cx.notify()` and `window.refresh()` so incoming traffic
        // paints immediately even when Tapline is unfocused behind a browser window.
        let (wake_tx, mut wake_rx) = tokio::sync::mpsc::unbounded_channel::<u64>();
        let bg_backend = backend.clone();
        backend.rt.spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_millis(80));
            let mut tick: u64 = 0;
            let mut last_ver = bg_backend.proxy_state.store.version();
            let mut last_bp_count = bg_backend.proxy_state.breakpoints.list_pending().len();
            let mut last_lan_sig = (
                bg_backend.proxy_state.pending_lan_ips.read().len(),
                bg_backend.proxy_state.approved_lan_ips.read().len(),
            );
            loop {
                ticker.tick().await;
                tick = tick.wrapping_add(1);
                let cur_ver = bg_backend.proxy_state.store.version();
                let cur_bp_count = bg_backend.proxy_state.breakpoints.list_pending().len();
                let cur_lan_sig = (
                    bg_backend.proxy_state.pending_lan_ips.read().len(),
                    bg_backend.proxy_state.approved_lan_ips.read().len(),
                );
                let should_wake = cur_ver != last_ver
                    || cur_bp_count != last_bp_count
                    || cur_lan_sig != last_lan_sig
                    || tick % 6 == 0;
                if should_wake {
                    last_ver = cur_ver;
                    last_bp_count = cur_bp_count;
                    last_lan_sig = cur_lan_sig;
                    if wake_tx.send(tick).is_err() {
                        break;
                    }
                }
            }
        });

        let mut ui_last_lan_sig = (
            backend.proxy_state.pending_lan_ips.read().len(),
            backend.proxy_state.approved_lan_ips.read().len(),
        );
        cx.spawn_in(window, async move |weak, cx| {
            while let Some(tick) = wake_rx.recv().await {
                let alive = weak.update_in(cx, |this, window, cx| {
                    let store_ver = this.backend.proxy_state.store.version();
                    let bps = this.backend.proxy_state.breakpoints.list_pending();
                    let bp_changed = bps.len() != this.cached_breakpoints.len()
                        || bps.first().map(|b| b.id) != this.cached_breakpoints.first().map(|b| b.id);
                    let cur_lan_sig = (
                        this.backend.proxy_state.pending_lan_ips.read().len(),
                        this.backend.proxy_state.approved_lan_ips.read().len(),
                    );
                    let mut dirty = false;

                    if cur_lan_sig != ui_last_lan_sig {
                        ui_last_lan_sig = cur_lan_sig;
                        dirty = true;
                    }

                    if store_ver != this.last_store_version {
                        this.last_store_version = store_ver;
                        this.refresh_all_snapshots(cx);
                        if this.auto_scroll && !this.cached_records.is_empty() {
                            this.list_scroll
                                .scroll_to_item(this.cached_records.len() - 1, ScrollStrategy::Bottom);
                        }
                        dirty = true;
                    }

                    if bp_changed {
                        if let Some(first) = bps.first()
                            && this.active_bp_id != Some(first.id)
                        {
                            this.active_bp_id = Some(first.id);
                            let st = first.status.map(|s| s.to_string()).unwrap_or_default();
                            let body = first.body_text.clone();
                            this.bp_status_input
                                .update(cx, |s, cx| s.set_value(st, window, cx));
                            this.bp_body_input
                                .update(cx, |s, cx| s.set_value(body, window, cx));
                        } else if bps.is_empty() {
                            this.active_bp_id = None;
                        }
                        this.cached_breakpoints = bps;
                        dirty = true;
                    }

                    if tick % 6 == 0 {
                        this.backend.sample_throughput(0.48);
                        if this.cached_stats.active_connections > 0 || tick % 12 == 0 {
                            dirty = true;
                        }
                    }

                    if let Some((_, _, at)) = &this.toast
                        && at.elapsed() > Duration::from_secs(3)
                    {
                        this.toast = None;
                        dirty = true;
                    }

                    if dirty {
                        cx.notify();
                        window.refresh();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        app
    }

    pub fn update_appearance<F>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: F,
    ) where
        F: FnOnce(&mut AppearanceConfig),
    {
        f(&mut self.appearance);
        apply_appearance(&self.appearance, Some(window), cx);
        {
            let mut cfg = self.backend.proxy_state.config.write();
            cfg.appearance = self.appearance.clone();
            let _ = cfg.save();
        }
        cx.notify();
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.toast = Some((msg.into(), is_error, Instant::now()));
        cx.notify();
    }

    pub fn refresh_all_snapshots(&mut self, cx: &mut Context<Self>) {
        let store = &self.backend.proxy_state.store;
        self.last_store_version = store.version();
        self.cached_apps = store.summarize_processes();
        self.cached_domains = store.summarize_domains();
        self.cached_sessions = store.list_sessions();
        self.cached_stats = store.stats();
        self.refresh_filtered_view(cx);
    }

    pub fn refresh_filtered_view(&mut self, cx: &mut Context<Self>) {
        let store = &self.backend.proxy_state.store;
        let qf = if self.sidebar_mode == SidebarMode::Starred {
            QuickFilter::Starred
        } else {
            self.quick_filter
        };
        self.cached_records = store.filtered_records(
            qf,
            &self.filter_query,
            self.selected_app.as_deref(),
            self.selected_host.as_deref(),
        );
        cx.notify();
    }

    pub fn selected_record(&self) -> Option<&TrafficRecord> {
        let id = self.selected_id?;
        self.cached_records.iter().find(|r| r.id == id)
    }

    pub fn close_inspector(&mut self, cx: &mut Context<Self>) {
        self.selected_id = None;
        self.compare_id = None;
        self.url_expanded = false;
        self.url_params_open = false;
        self.drawer = ActiveDrawer::None;
        cx.notify();
    }

    pub fn clear_compare(&mut self, cx: &mut Context<Self>) {
        self.compare_id = None;
        if self.drawer == ActiveDrawer::Diff {
            self.drawer = ActiveDrawer::None;
        }
        cx.notify();
    }

    pub fn select_record(
        &mut self,
        id: RecordId,
        as_compare: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if as_compare && self.selected_id.is_some() {
            if self.compare_id == Some(id) || self.selected_id == Some(id) {
                // Ctrl+Click the compared row (or primary row) again -> toggle comparison OFF cleanly
                self.clear_compare(cx);
            } else {
                self.compare_id = Some(id);
                cx.notify();
            }
            return;
        }
        if self.compare_id == Some(id) {
            self.compare_id = None;
        }
        self.selected_id = Some(id);
        self.auto_scroll = false;
        self.url_expanded = false;
        self.url_params_open = false;

        if let Some(rec) = self.cached_records.iter().find(|r| r.id == id).cloned() {
            if rec.protocol == Protocol::Sse && self.inspector_tab == InspectorTab::Body {
                self.inspector_tab = InspectorTab::AiSse;
            } else if rec.protocol == Protocol::WebSocket
                && matches!(self.inspector_tab, InspectorTab::Body | InspectorTab::AiSse)
            {
                self.inspector_tab = InspectorTab::WsFrames;
            } else if rec.protocol != Protocol::Sse && self.inspector_tab == InspectorTab::AiSse {
                self.inspector_tab = InspectorTab::Body;
            } else if rec.protocol != Protocol::WebSocket
                && self.inspector_tab == InspectorTab::WsFrames
            {
                self.inspector_tab = InspectorTab::Body;
            }

            if self.last_note_record_id != Some(id) {
                self.last_note_record_id = Some(id);
                let note = rec.note.clone();
                self.note_input
                    .update(cx, |s, cx| s.set_value(note, window, cx));
            }
        }
        cx.notify();
    }

    pub fn open_edit_replay(&mut self, rec: &TrafficRecord, window: &mut Window, cx: &mut Context<Self>) {
        self.replay_method = rec.request.method.clone();
        self.replay_source_id = Some(rec.id);
        let url = rec.request.url.clone();
        let headers = rec
            .request
            .headers
            .iter()
            .map(|h| format!("{}: {}", h.name, h.value))
            .collect::<Vec<_>>()
            .join("\n");
        let body = self
            .backend
            .proxy_state
            .store
            .bodies
            .load(&rec.request.body)
            .ok()
            .and_then(|b| {
                let d = decode_body(
                    b,
                    rec.request.content_type.as_deref(),
                    rec.request.content_encoding.as_deref(),
                );
                d.pretty_text.or(d.text)
            })
            .unwrap_or_default();

        self.replay_url_input
            .update(cx, |s, cx| s.set_value(url, window, cx));
        self.replay_headers_input
            .update(cx, |s, cx| s.set_value(headers, window, cx));
        self.replay_body_input
            .update(cx, |s, cx| s.set_value(body, window, cx));
        self.external_edit_file = None;
        self.drawer = ActiveDrawer::EditReplay;
        cx.notify();
    }

    pub fn send_replay_from_drawer(&mut self, cx: &mut Context<Self>) {
        let lang = self.lang();
        let url = self.replay_url_input.read(cx).value().trim().to_string();
        if url.is_empty() {
            self.show_toast(tr(lang, "URL 不能为空", "URL cannot be empty"), true, cx);
            return;
        }
        let headers_raw = self.replay_headers_input.read(cx).value().to_string();
        let headers: Vec<HeaderEntry> = headers_raw
            .lines()
            .filter_map(|line| {
                let (k, v) = line.split_once(':')?;
                Some(HeaderEntry::new(k.trim(), v.trim()))
            })
            .collect();
        let body = Bytes::from(self.replay_body_input.read(cx).value().to_string().into_bytes());

        self.backend.replay_async(ReplayRequest {
            method: self.replay_method.clone(),
            url,
            headers,
            body,
            source_record_id: self.replay_source_id,
        });
        self.drawer = ActiveDrawer::None;
        self.show_toast(tr(lang, "已发出重放请求", "Replay request dispatched"), false, cx);
    }

    pub fn repeat_record(&mut self, rec: &TrafficRecord, cx: &mut Context<Self>) {
        let lang = self.lang();
        let body = self
            .backend
            .proxy_state
            .store
            .bodies
            .load(&rec.request.body)
            .unwrap_or_default();
        self.backend.replay_async(ReplayRequest {
            method: rec.request.method.clone(),
            url: rec.request.url.clone(),
            headers: rec.request.headers.clone(),
            body,
            source_record_id: Some(rec.id),
        });
        self.show_toast(
            match lang {
                Language::ZhCn => format!("正在重放 #{} {}", rec.id, rec.request.method),
                Language::EnUs => format!("Repeating #{} {}", rec.id, rec.request.method),
            },
            false,
            cx,
        );
    }

    pub fn add_host_to_ssl_bypass(&mut self, host: &str, cx: &mut Context<Self>) {
        let lang = self.lang();
        {
            let mut cfg = self.backend.proxy_state.config.write();
            cfg.rules.add_ssl_bypass(host, "从流量列表一键添加");
            let _ = cfg.save();
        }
        self.show_toast(
            match lang {
                Language::ZhCn => format!("已将 {host} 加入 SSL 透传名单"),
                Language::EnUs => format!("Added {host} to SSL Bypass (tunnel)"),
            },
            false,
            cx,
        );
    }

    pub fn remove_host_from_ssl_bypass(&mut self, host: &str, cx: &mut Context<Self>) {
        let lang = self.lang();
        {
            let mut cfg = self.backend.proxy_state.config.write();
            cfg.rules.ssl_bypass.retain(|r| {
                !(r.host_pattern.eq_ignore_ascii_case(host)
                    || tapline_core::rules::wildcard_match(&r.host_pattern, host))
            });
            let _ = cfg.save();
        }
        self.show_toast(
            match lang {
                Language::ZhCn => format!("已取消 {host} 的 SSL 透传"),
                Language::EnUs => format!("Removed {host} from SSL Bypass"),
            },
            false,
            cx,
        );
    }

    pub fn add_host_to_insecure_dev(&mut self, host: &str, cx: &mut Context<Self>) {
        let lang = self.lang();
        {
            let mut cfg = self.backend.proxy_state.config.write();
            if !cfg
                .insecure_upstream_hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(host))
            {
                cfg.insecure_upstream_hosts.push(host.to_string());
                let _ = cfg.save();
            }
        }
        self.show_toast(
            match lang {
                Language::ZhCn => format!("已信任开发自签证书域名：{host}"),
                Language::EnUs => format!("Allowed self-signed upstream cert for {host}"),
            },
            false,
            cx,
        );
    }

    pub fn remove_host_from_insecure_dev(&mut self, host: &str, cx: &mut Context<Self>) {
        let lang = self.lang();
        {
            let mut cfg = self.backend.proxy_state.config.write();
            cfg.insecure_upstream_hosts
                .retain(|h| !h.eq_ignore_ascii_case(host));
            let _ = cfg.save();
        }
        self.show_toast(
            match lang {
                Language::ZhCn => format!("已取消自签证书信任：{host}"),
                Language::EnUs => format!("Removed self-signed cert trust for {host}"),
            },
            false,
            cx,
        );
    }

    pub fn run_global_search(&mut self, query: &str) {
        self.search_results = self.backend.proxy_state.store.global_search(&SearchOptions {
            query: query.to_string(),
            regex: self.search_regex,
            case_sensitive: self.search_case,
            search_url: true,
            search_headers: true,
            search_body: true,
        });
    }

    pub fn open_settings(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.settings_section = section;
        self.drawer = ActiveDrawer::None;
        self.page = MainPage::Settings;
        cx.notify();
    }

    pub fn has_active_filters(&self) -> bool {
        !self.filter_query.is_empty()
            || self.quick_filter != QuickFilter::All
            || self.selected_app.is_some()
            || self.selected_host.is_some()
            || self.sidebar_mode == SidebarMode::Starred
    }

    pub fn clear_all_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.filter_query = FilterQuery::default();
        self.quick_filter = QuickFilter::All;
        self.selected_app = None;
        self.selected_host = None;
        if self.sidebar_mode == SidebarMode::Starred {
            self.sidebar_mode = SidebarMode::Apps;
        }
        self.refresh_filtered_view(cx);
    }

    pub fn has_filter_token(&self, token: &str) -> bool {
        self.filter_query
            .raw
            .split_whitespace()
            .any(|p| p.eq_ignore_ascii_case(token))
    }

    pub fn toggle_filter_token(&mut self, token: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut parts: Vec<String> = self
            .filter_query
            .raw
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        if let Some(pos) = parts.iter().position(|p| p.eq_ignore_ascii_case(token)) {
            parts.remove(pos);
        } else {
            parts.push(token.to_string());
        }
        let next = parts.join(" ");
        self.filter_input
            .update(cx, |s, cx| s.set_value(next.clone(), window, cx));
        self.filter_query = FilterQuery::parse(&next);
        self.refresh_filtered_view(cx);
    }

    pub fn append_filter_token(&mut self, token: &str, window: &mut Window, cx: &mut Context<Self>) {
        let cur = self.filter_query.raw.trim();
        let next = if cur.is_empty() {
            token.to_string()
        } else if self.has_filter_token(token) {
            cur.to_string()
        } else {
            format!("{cur} {token}")
        };
        self.filter_input
            .update(cx, |s, cx| s.set_value(next.clone(), window, cx));
        self.filter_query = FilterQuery::parse(&next);
        self.refresh_filtered_view(cx);
    }

    pub fn apply_clash_tun_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang();
        {
            let mut c = self.backend.proxy_state.config.write();
            c.upstream.mode = UpstreamMode::ManualHttp;
            c.upstream.host = "127.0.0.1".into();
            c.upstream.port = 7890;
            c.upstream.username.clear();
            c.upstream.password.clear();
            let _ = c.save();
        }
        self.settings_upstream_host
            .update(cx, |s, cx| s.set_value("127.0.0.1".to_string(), window, cx));
        self.settings_upstream_port
            .update(cx, |s, cx| s.set_value("7890".to_string(), window, cx));
        self.settings_upstream_user
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.settings_upstream_pass
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.show_toast(
            tr(
                lang,
                "已应用 Clash Party / Mihomo TUN 预设 (127.0.0.1:7890)",
                "Applied Clash / Mihomo TUN preset (127.0.0.1:7890)",
            ),
            false,
            cx,
        );
    }

    fn url_pattern_for_record(rec: &TrafficRecord) -> String {
        let path_only = rec
            .request
            .path_and_query
            .split('?')
            .next()
            .unwrap_or("/");
        format!("*{}://{}{}*", rec.request.scheme, rec.request.host, path_only)
    }

    pub fn quick_mock_record(&mut self, rec: &TrafficRecord, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang();
        let mocks_dir = AppConfig::data_dir().join("mocks");
        let _ = std::fs::create_dir_all(&mocks_dir);
        let safe_host: String = rec
            .request
            .host
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(24)
            .collect();
        let ext = if rec
            .response
            .as_ref()
            .is_some_and(|r| r.body_kind == BodyKind::Json)
        {
            "json"
        } else {
            "txt"
        };
        let file_path = mocks_dir.join(format!(
            "mock-{safe_host}-{}.{ext}",
            chrono::Utc::now().timestamp()
        ));
        let content = rec
            .response
            .as_ref()
            .and_then(|resp| {
                self.backend
                    .proxy_state
                    .store
                    .bodies
                    .load(&resp.body)
                    .ok()
                    .and_then(|b| {
                        let d = decode_body(
                            b,
                            resp.content_type.as_deref(),
                            resp.content_encoding.as_deref(),
                        );
                        d.pretty_text.or(d.text)
                    })
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "{\n  \"code\": 0,\n  \"msg\": \"mocked by Tapline\",\n  \"data\": {}\n}\n".into());
        let _ = std::fs::write(&file_path, content);

        let pattern = Self::url_pattern_for_record(rec);
        let status = rec.status_code().unwrap_or(200);
        let rule = MapLocalRule {
            id: format!("mock-{}", chrono::Utc::now().timestamp_millis()),
            name: format!("Mock {} {}", rec.request.method, rec.request.host),
            enabled: true,
            url_pattern: pattern,
            exclude_pattern: String::new(),
            method: Some(rec.request.method.clone()),
            local_path: file_path.clone(),
            status_code: status,
            content_type: rec.response.as_ref().and_then(|r| r.content_type.clone()),
            extra_headers: vec![],
        };
        {
            let mut cfg = self.backend.proxy_state.config.write();
            cfg.rules.master_enabled = true;
            cfg.rules.map_local.push(rule);
            let _ = cfg.save();
        }
        self.rule_tab = RuleTab::MapLocal;
        self.drawer = ActiveDrawer::None;
        self.page = MainPage::Rules;
        let _ = window;
        self.show_toast(
            match lang {
                Language::ZhCn => format!("已保存响应并创建 Mock 规则：{}", file_path.display()),
                Language::EnUs => format!("Created Mock rule from response: {}", file_path.display()),
            },
            false,
            cx,
        );
    }

    pub fn quick_map_remote_record(&mut self, rec: &TrafficRecord, window: &mut Window, cx: &mut Context<Self>) {
        let pattern = Self::url_pattern_for_record(rec);
        self.rule_tab = RuleTab::MapRemote;
        self.rule_name_input.update(cx, |s, cx| {
            s.set_value(format!("转发 {} 到本地", rec.request.host), window, cx)
        });
        self.rule_pattern_input
            .update(cx, |s, cx| s.set_value(pattern, window, cx));
        self.rule_method_input
            .update(cx, |s, cx| s.set_value("!OPTIONS".to_string(), window, cx));
        self.rule_exclude_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.rule_target_input
            .update(cx, |s, cx| s.set_value("http://127.0.0.1:8080".to_string(), window, cx));
        self.rule_extra_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.drawer = ActiveDrawer::None;
        self.page = MainPage::Rules;
        cx.notify();
    }

    pub fn quick_rewrite_record(&mut self, rec: &TrafficRecord, window: &mut Window, cx: &mut Context<Self>) {
        let pattern = Self::url_pattern_for_record(rec);
        self.rule_tab = RuleTab::Rewrite;
        self.rule_name_input.update(cx, |s, cx| {
            s.set_value(format!("改写 {}", rec.request.host), window, cx)
        });
        self.rule_pattern_input
            .update(cx, |s, cx| s.set_value(pattern, window, cx));
        self.rule_method_input
            .update(cx, |s, cx| s.set_value(rec.request.method.clone(), window, cx));
        self.rule_exclude_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.drawer = ActiveDrawer::None;
        self.page = MainPage::Rules;
        cx.notify();
    }

    pub fn quick_breakpoint_record(&mut self, rec: &TrafficRecord, cx: &mut Context<Self>) {
        let lang = self.lang();
        let pattern = Self::url_pattern_for_record(rec);
        {
            let mut cfg = self.backend.proxy_state.config.write();
            cfg.rules.master_enabled = true;
            cfg.rules.breakpoints.push(BreakpointRule {
                id: format!("bp-{}", chrono::Utc::now().timestamp_millis()),
                name: format!("断点 {} {}", rec.request.method, rec.request.host),
                enabled: true,
                url_pattern: pattern,
                exclude_pattern: String::new(),
                method: Some(rec.request.method.clone()),
                phase: BreakpointPhase::Both,
            });
            let _ = cfg.save();
        }
        self.show_toast(
            tr(
                lang,
                "已为该接口添加断点：下次请求到来时将在主列表上方暂停供编辑",
                "Breakpoint added: next matching request will pause at top of list",
            ),
            false,
            cx,
        );
    }

    pub fn quick_block_record(&mut self, rec: &TrafficRecord, cx: &mut Context<Self>) {
        let lang = self.lang();
        let pattern = Self::url_pattern_for_record(rec);
        {
            let mut cfg = self.backend.proxy_state.config.write();
            cfg.rules.master_enabled = true;
            cfg.rules.blocks.push(BlockRule {
                id: format!("blk-{}", chrono::Utc::now().timestamp_millis()),
                name: format!("屏蔽 {} {}", rec.request.method, rec.request.host),
                enabled: true,
                url_pattern: pattern,
                exclude_pattern: String::new(),
                method: Some(rec.request.method.clone()),
                status_code: 403,
                body: r#"{"error":"blocked by Tapline"}"#.into(),
            });
            let _ = cfg.save();
        }
        self.show_toast(
            tr(lang, "已添加屏蔽规则（直接返回 403）", "Added Block rule (returns 403)"),
            false,
            cx,
        );
    }

    pub fn quick_flip_dark_light(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let currently_dark = effective_preset(&self.appearance).is_dark();
        self.update_appearance(window, cx, |a| {
            a.follow_system_theme = false;
            a.theme_preset = if currently_dark {
                ThemePreset::FluentLight
            } else {
                ThemePreset::FluentDark
            };
        });
    }

    pub fn toggle_layout(&mut self, cx: &mut Context<Self>) {
        self.layout = match self.layout {
            LayoutMode::SplitRight => LayoutMode::SplitBottom,
            LayoutMode::SplitBottom => LayoutMode::SplitRight,
        };
        {
            let mut cfg = self.backend.proxy_state.config.write();
            cfg.layout = self.layout;
            let _ = cfg.save();
        }
        cx.notify();
    }

    // Action handlers
    fn on_focus_filter(&mut self, _: &FocusFilter, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != MainPage::Traffic {
            self.page = MainPage::Traffic;
        }
        self.filter_input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn on_open_search(&mut self, _: &OpenSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.drawer = ActiveDrawer::None;
        self.page = MainPage::Search;
        self.search_input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn on_clear(&mut self, _: &ClearTraffic, _: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang();
        self.backend.proxy_state.store.clear_active_session();
        self.selected_id = None;
        self.compare_id = None;
        self.refresh_all_snapshots(cx);
        self.show_toast(tr(lang, "已清空当前会话", "Session cleared"), false, cx);
    }

    fn on_repeat(&mut self, _: &RepeatSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(rec) = self.selected_record().cloned() {
            self.repeat_record(&rec, cx);
        }
    }

    fn on_toggle_layout(&mut self, _: &ToggleLayout, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_layout(cx);
    }

    fn on_toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_flip_dark_light(window, cx);
    }

    fn on_close_drawer(&mut self, _: &CloseDrawer, _: &mut Window, cx: &mut Context<Self>) {
        if self.drawer != ActiveDrawer::None {
            self.drawer = ActiveDrawer::None;
            cx.notify();
        } else if self.filter_builder_open {
            self.filter_builder_open = false;
            cx.notify();
        } else if self.page != MainPage::Traffic {
            self.page = MainPage::Traffic;
            cx.notify();
        } else if self.compare_id.is_some() {
            self.compare_id = None;
            cx.notify();
        } else if self.selected_id.is_some() {
            self.close_inspector(cx);
        }
    }

    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = !self.sidebar_visible;
        cx.notify();
    }

    fn on_select_prev(&mut self, _: &SelectPrev, window: &mut Window, cx: &mut Context<Self>) {
        if self.cached_records.is_empty() {
            return;
        }
        let next_idx = match self
            .selected_id
            .and_then(|id| self.cached_records.iter().position(|r| r.id == id))
        {
            Some(ix) => ix.saturating_sub(1),
            None => self.cached_records.len() - 1,
        };
        let id = self.cached_records[next_idx].id;
        self.list_scroll
            .scroll_to_item(next_idx, ScrollStrategy::Nearest);
        self.select_record(id, false, window, cx);
    }

    fn on_select_next(&mut self, _: &SelectNext, window: &mut Window, cx: &mut Context<Self>) {
        if self.cached_records.is_empty() {
            return;
        }
        let next_idx = match self
            .selected_id
            .and_then(|id| self.cached_records.iter().position(|r| r.id == id))
        {
            Some(ix) => (ix + 1).min(self.cached_records.len() - 1),
            None => 0,
        };
        let id = self.cached_records[next_idx].id;
        self.list_scroll
            .scroll_to_item(next_idx, ScrollStrategy::Nearest);
        self.select_record(id, false, window, cx);
    }
}

impl Render for TaplineApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cur_ver = self.backend.proxy_state.store.version();
        if cur_ver != self.last_store_version {
            self.last_store_version = cur_ver;
            let store = &self.backend.proxy_state.store;
            self.cached_apps = store.summarize_processes();
            self.cached_domains = store.summarize_domains();
            self.cached_sessions = store.list_sessions();
            self.cached_stats = store.stats();
            let qf = if self.sidebar_mode == SidebarMode::Starred {
                QuickFilter::Starred
            } else {
                self.quick_filter
            };
            self.cached_records = store.filtered_records(
                qf,
                &self.filter_query,
                self.selected_app.as_deref(),
                self.selected_host.as_deref(),
            );
        }
        let p = Palette::from_appearance(&self.appearance);

        let body_area: AnyElement = match self.page {
            MainPage::Traffic => {
                let has_selected = self.selected_record().is_some();
                let main_split = if has_selected {
                    match self.layout {
                        LayoutMode::SplitRight => h_resizable("tapline-main-h")
                            .child(
                                resizable_panel()
                                    .size(px(680.0))
                                    .size_range(px(360.0)..px(1400.0))
                                    .child(self.render_traffic_card(p, window, cx)),
                            )
                            .child(
                                resizable_panel()
                                    .size_range(px(360.0)..px(1400.0))
                                    .child(self.render_inspector_card(p, window, cx)),
                            )
                            .into_any_element(),
                        LayoutMode::SplitBottom => v_resizable("tapline-main-v")
                            .child(
                                resizable_panel()
                                    .size(px(380.0))
                                    .size_range(px(180.0)..px(900.0))
                                    .child(self.render_traffic_card(p, window, cx)),
                            )
                            .child(
                                resizable_panel()
                                    .size_range(px(220.0)..px(900.0))
                                    .child(self.render_inspector_card(p, window, cx)),
                            )
                            .into_any_element(),
                    }
                } else {
                    // When no request is selected (or user closed Inspector), Traffic Table expands to 100% full width!
                    self.render_traffic_card(p, window, cx).into_any_element()
                };
                if self.sidebar_visible {
                    h_resizable("tapline-root-split")
                        .child(
                            resizable_panel()
                                .size(px(216.0))
                                .size_range(px(176.0)..px(320.0))
                                .child(self.render_sidebar_card(p, window, cx)),
                        )
                        .child(resizable_panel().child(main_split))
                        .into_any_element()
                } else {
                    main_split
                }
            }
            MainPage::Rules => self.render_rules_page(p, window, cx).into_any_element(),
            MainPage::Mobile => self.render_mobile_page(p, cx).into_any_element(),
            MainPage::Search => self.render_search_page(p, cx).into_any_element(),
            MainPage::Codec => self.render_codec_page(p, cx).into_any_element(),
            MainPage::Settings => self.render_settings_page(p, cx).into_any_element(),
        };

        div()
            .id("tapline-root")
            .key_context("TaplineWorkspace")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_focus_filter))
            .on_action(cx.listener(Self::on_open_search))
            .on_action(cx.listener(Self::on_clear))
            .on_action(cx.listener(Self::on_repeat))
            .on_action(cx.listener(Self::on_toggle_layout))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_close_drawer))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_select_prev))
            .on_action(cx.listener(Self::on_select_next))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .text_color(p.ink)
            .text_size(p.ui_fs)
            .ui_text()
            .child(self.render_title_bar(p, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .pr(px(6.0))
                    .pb(px(4.0))
                    .child(self.render_activity_rail(p, cx))
                    .child(div().flex_1().min_w_0().h_full().child(body_area)),
            )
            .child(self.render_status_bar(p, cx))
            .when(self.drawer != ActiveDrawer::None, |el| {
                el.child(self.render_active_drawer(p, window, cx))
            })
            .when_some(self.toast.clone(), |el, (msg, is_err, _)| {
                el.child(
                    div()
                        .absolute()
                        .right(px(16.0))
                        .bottom(px(38.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(p.control_radius)
                        .bg(p.flyout)
                        .border_1()
                        .border_color(if is_err { p.danger } else { p.stroke_strong })
                        .shadow_lg()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(12.0))
                        .text_color(if is_err { p.danger } else { p.ink })
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded_full()
                                .bg(if is_err { p.danger } else { p.success }),
                        )
                        .child(msg),
                )
            })
    }
}
