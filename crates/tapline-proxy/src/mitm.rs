use std::collections::HashSet;
use std::fs;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context as TaskContext, Poll};
use std::time::{Duration, Instant};

use anyhow::Result;
use bytes::Bytes;
use chrono::Utc;
use http::{HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode, Version};
use http_body_util::{BodyExt, Full, StreamBody, combinators::BoxBody};
use hyper::body::{Frame, Incoming};
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as AutoServerBuilder;
use parking_lot::RwLock;
use tapline_core::body::{decode_body, detect_body_kind};
use tapline_core::rules::{apply_rewrite_to_body, apply_rewrite_to_headers, wildcard_match};
use tapline_core::*;
use tapline_win::{DetectedUpstream, resolve_tcp_client_process};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_rustls::TlsAcceptor;
use tracing::{debug, warn};

use crate::breakpoint::{BreakpointBroker, BreakpointDecision};
use crate::ca::CertAuthority;
use crate::portal::{
    is_portal_request, render_lan_approval_pending_response, serve_portal_request,
};
use crate::upstream::{RustlsUpstreamConnector, UpstreamConnector, resolve_upstream_for_host};
use crate::ws::relay_websocket_with_tap;

pub type ProxyBoxBody = BoxBody<Bytes, hyper::Error>;

pub struct ProxyRuntimeState {
    pub config: RwLock<AppConfig>,
    pub detected_upstream: RwLock<Option<DetectedUpstream>>,
    pub recording: AtomicBool,
    pub store: Arc<TrafficStore>,
    pub ca: Arc<CertAuthority>,
    pub connector: Arc<dyn UpstreamConnector>,
    pub breakpoints: Arc<BreakpointBroker>,
    pub approved_lan_ips: RwLock<HashSet<String>>,
    pub pending_lan_ips: RwLock<Vec<String>>,
    pub lan_auto_approve: AtomicBool,
}

impl ProxyRuntimeState {
    pub fn new(
        config: AppConfig,
        store: Arc<TrafficStore>,
        ca: Arc<CertAuthority>,
    ) -> Result<Arc<Self>> {
        let connector: Arc<dyn UpstreamConnector> = Arc::new(RustlsUpstreamConnector::new()?);
        Ok(Arc::new(Self {
            config: RwLock::new(config),
            detected_upstream: RwLock::new(None),
            recording: AtomicBool::new(true),
            store,
            ca,
            connector,
            breakpoints: Arc::new(BreakpointBroker::new()),
            approved_lan_ips: RwLock::new(HashSet::new()),
            pending_lan_ips: RwLock::new(Vec::new()),
            lan_auto_approve: AtomicBool::new(false),
        }))
    }

    pub fn is_recording(&self) -> bool {
        self.recording.load(Ordering::Relaxed)
    }

    pub fn set_recording(&self, on: bool) {
        self.recording.store(on, Ordering::Relaxed);
    }

    pub fn is_lan_auto_approve(&self) -> bool {
        self.lan_auto_approve.load(Ordering::Relaxed)
    }

    pub fn set_lan_auto_approve(&self, on: bool) {
        self.lan_auto_approve.store(on, Ordering::Relaxed);
    }

    pub fn approve_lan_ip(&self, ip: &str) {
        self.approved_lan_ips.write().insert(ip.to_string());
        self.pending_lan_ips.write().retain(|x| x != ip);
    }

    pub fn revoke_lan_ip(&self, ip: &str) {
        self.approved_lan_ips.write().remove(ip);
    }

    pub fn reject_pending_lan_ip(&self, ip: &str) {
        self.pending_lan_ips.write().retain(|x| x != ip);
    }

    pub fn approved_lan_ips_list(&self) -> Vec<String> {
        let mut list: Vec<String> = self.approved_lan_ips.read().iter().cloned().collect();
        list.sort();
        list
    }

    /// Records a LAN device that accessed the built-in cert portal (`/cert`, `tapline.cert`)
    /// so it immediately appears in the desktop LAN device list even before proxied traffic arrives.
    pub fn note_lan_device_seen(&self, peer_addr: SocketAddr) {
        if peer_addr.ip().is_loopback() {
            return;
        }
        let ip_str = peer_addr.ip().to_string();
        if self.approved_lan_ips.read().contains(&ip_str) {
            return;
        }
        if self.is_lan_auto_approve() {
            self.approved_lan_ips.write().insert(ip_str);
            return;
        }
        let mut pending = self.pending_lan_ips.write();
        if !pending.contains(&ip_str) {
            pending.push(ip_str);
        }
    }

    pub fn check_or_enqueue_lan_client(&self, peer_addr: SocketAddr) -> bool {
        if peer_addr.ip().is_loopback() {
            return true;
        }
        let ip_str = peer_addr.ip().to_string();
        if self.approved_lan_ips.read().contains(&ip_str) {
            return true;
        }
        if self.is_lan_auto_approve() {
            self.approved_lan_ips.write().insert(ip_str);
            return true;
        }
        let mut pending = self.pending_lan_ips.write();
        if !pending.contains(&ip_str) {
            pending.push(ip_str);
        }
        false
    }
}

pub struct ProxyServerHandle {
    pub listen_addr: SocketAddr,
    shutdown_tx: watch::Sender<bool>,
    stopped_rx: watch::Receiver<bool>,
}

impl ProxyServerHandle {
    pub fn stop(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    pub async fn stop_and_wait(&self) {
        let _ = self.shutdown_tx.send(true);
        let mut rx = self.stopped_rx.clone();
        let _ = tokio::time::timeout(Duration::from_millis(800), rx.wait_for(|v| *v)).await;
    }
}

pub struct ProxyController;

impl ProxyController {
    pub async fn start(
        state: Arc<ProxyRuntimeState>,
        bind_addr: SocketAddr,
    ) -> Result<ProxyServerHandle> {
        let listener = TcpListener::bind(bind_addr).await?;
        let listen_addr = listener.local_addr()?;
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let (stopped_tx, stopped_rx) = watch::channel(false);

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, peer_addr)) => {
                                let st = state.clone();
                                tokio::spawn(async move {
                                    if let Err(err) = handle_client_connection(st, stream, peer_addr).await {
                                        debug!("client conn {peer_addr} ended: {err}");
                                    }
                                });
                            }
                            Err(e) => {
                                warn!("proxy accept error: {e}");
                                tokio::time::sleep(Duration::from_millis(20)).await;
                            }
                        }
                    }
                }
            }
            drop(listener);
            let _ = stopped_tx.send(true);
        });

        Ok(ProxyServerHandle {
            listen_addr,
            shutdown_tx,
            stopped_rx,
        })
    }
}

async fn handle_client_connection(
    state: Arc<ProxyRuntimeState>,
    stream: TcpStream,
    peer_addr: SocketAddr,
) -> Result<()> {
    let _ = stream.set_nodelay(true);

    // LAN security gate: non-loopback clients require explicit LAN mode.
    // Individual device approval is enforced per-request so mobile devices can
    // always reach the built-in cert download portal (`http://<IP>:<port>/cert`).
    if !peer_addr.ip().is_loopback() && !state.config.read().allow_lan {
        return Ok(());
    }

    let process = if peer_addr.ip().is_loopback() {
        resolve_tcp_client_process(peer_addr.ip(), peer_addr.port())
    } else {
        Some(ProcessInfo {
            pid: 0,
            name: format!("LAN {}", peer_addr.ip()),
            path: None,
        })
    };
    state.store.inc_connections();
    let _guard = ConnectionGuard(state.store.clone());

    let io = TokioIo::new(stream);
    let svc_state = state.clone();
    let service = service_fn(move |req: Request<Incoming>| {
        let st = svc_state.clone();
        let proc_info = process.clone();
        async move {
            if req.method() == Method::CONNECT {
                handle_connect(st, req, peer_addr, proc_info).await
            } else {
                handle_http_request(st, req, "http", None, peer_addr, proc_info).await
            }
        }
    });

    let _ = hyper::server::conn::http1::Builder::new()
        .preserve_header_case(true)
        .title_case_headers(true)
        .serve_connection(io, service)
        .with_upgrades()
        .await;
    Ok(())
}

async fn handle_connect(
    state: Arc<ProxyRuntimeState>,
    req: Request<Incoming>,
    peer_addr: SocketAddr,
    process: Option<ProcessInfo>,
) -> Result<Response<ProxyBoxBody>, hyper::Error> {
    if !state.check_or_enqueue_lan_client(peer_addr) {
        return Ok(Response::builder()
            .status(StatusCode::FORBIDDEN)
            .body(full_box(Bytes::from_static(
                b"Tapline: approve this LAN device on desktop first",
            )))
            .unwrap());
    }

    let authority = req.uri().authority().map(|a| a.to_string()).unwrap_or_default();
    let (host, port) = split_host_port(&authority, 443);

    let (ssl_decrypt, bypass_ssl) = {
        let cfg = state.config.read();
        (cfg.ssl_decrypt_enabled, cfg.rules.should_bypass_ssl(&host))
    };

    let host_clone = host.clone();
    let state_clone = state.clone();
    let proc_clone = process.clone();

    tokio::spawn(async move {
        match hyper::upgrade::on(req).await {
            Ok(upgraded) => {
                let mut client_io = TokioIo::new(upgraded);
                if !ssl_decrypt || bypass_ssl {
                    run_tunnel(
                        state_clone,
                        client_io,
                        host_clone,
                        port,
                        peer_addr,
                        proc_clone,
                        "SSL Bypass",
                        "TLS Passthrough Tunnel",
                    )
                    .await;
                } else {
                    // Sniff the first few bytes of the CONNECT tunnel before invoking TLS MITM.
                    // Non-TLS protocols tunneled over port 443 (e.g., Telegram MTProto, SSH,
                    // custom TCP/game protocols) are transparently passed through instead of
                    // failing with InvalidContentType.
                    let mut peek = [0u8; 3];
                    let mut filled = 0usize;
                    let sniff_res = tokio::time::timeout(Duration::from_secs(10), async {
                        while filled < 3 {
                            match client_io.read(&mut peek[filled..]).await {
                                Ok(0) => break,
                                Ok(n) => {
                                    filled += n;
                                    // Fast-exit if the very first byte already cannot be TLS
                                    if filled >= 1 && peek[0] != 0x16 && (peek[0] & 0x80) == 0 {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        filled
                    })
                    .await;

                    let n = sniff_res.unwrap_or(0);
                    if n == 0 {
                        // Client opened a speculative CONNECT and closed without sending data.
                        return;
                    }
                    let prefixed = PrefixedStream::new(peek[..n].to_vec(), client_io);
                    if is_tls_client_hello(&peek[..n]) {
                        run_mitm_tls(
                            state_clone,
                            prefixed,
                            host_clone,
                            port,
                            peer_addr,
                            proc_clone,
                        )
                        .await;
                    } else {
                        run_tunnel(
                            state_clone,
                            prefixed,
                            host_clone,
                            port,
                            peer_addr,
                            proc_clone,
                            "Non-TLS Passthrough",
                            "Auto TCP Tunnel (Non-TLS)",
                        )
                        .await;
                    }
                }
            }
            Err(e) => {
                debug!("CONNECT upgrade error for {host_clone}:{port}: {e}");
            }
        }
    });

    Ok(Response::builder()
        .status(StatusCode::OK)
        .body(full_box(Bytes::new()))
        .unwrap())
}

/// Checks whether the leading bytes inside a CONNECT tunnel look like a TLS ClientHello
/// (TLS 1.0–1.3 Handshake record `0x16 0x03 0x00..=0x04`, or legacy SSLv2 ClientHello).
fn is_tls_client_hello(buf: &[u8]) -> bool {
    if buf.len() >= 3 && buf[0] == 0x16 && buf[1] == 0x03 && buf[2] <= 0x04 {
        return true;
    }
    if buf.len() >= 3 && (buf[0] & 0x80) != 0 && buf[2] == 0x01 {
        return true;
    }
    false
}

/// Wraps an `AsyncRead + AsyncWrite` stream with an already-read prefix buffer so
/// sniffed bytes are transparently replayed to the downstream consumer (TLS or raw tunnel).
struct PrefixedStream<I> {
    prefix: Vec<u8>,
    pos: usize,
    inner: I,
}

impl<I> PrefixedStream<I> {
    fn new(prefix: Vec<u8>, inner: I) -> Self {
        Self {
            prefix,
            pos: 0,
            inner,
        }
    }
}

impl<I: AsyncRead + Unpin> AsyncRead for PrefixedStream<I> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.pos < self.prefix.len() {
            let remaining = &self.prefix[self.pos..];
            let to_copy = remaining.len().min(buf.remaining());
            buf.put_slice(&remaining[..to_copy]);
            self.pos += to_copy;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<I: AsyncWrite + Unpin> AsyncWrite for PrefixedStream<I> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_tunnel<I>(
    state: Arc<ProxyRuntimeState>,
    mut client_io: I,
    host: String,
    port: u16,
    peer_addr: SocketAddr,
    process: Option<ProcessInfo>,
    hit_kind: &str,
    hit_name: &str,
) where
    I: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let started = Instant::now();
    let upstream = {
        let cfg = state.config.read();
        let det = state.detected_upstream.read();
        resolve_upstream_for_host(&cfg.upstream, det.as_ref(), &host)
    };

    let record_id = if state.is_recording() {
        Some(state.store.insert_record(TrafficRecord {
            id: 0,
            session_id: 0,
            started_at: Utc::now(),
            protocol: Protocol::Tunnel,
            state: RecordState::Pending,
            process: process.clone(),
            client_addr: peer_addr.to_string(),
            request: RequestPart {
                method: "CONNECT".into(),
                scheme: "https".into(),
                host: host.clone(),
                port,
                path_and_query: format!("{host}:{port}"),
                url: format!("https://{host}:{port}"),
                http_version: "HTTP/1.1".into(),
                headers: vec![],
                body: BodyRef::Empty,
                content_type: None,
                content_encoding: None,
                raw_size: 0,
            },
            response: None,
            timing: TimingBreakdown::default(),
            failure: None,
            sse_events: vec![],
            ws_frames: vec![],
            rule_hits: vec![RuleHit {
                kind: hit_kind.into(),
                rule_name: hit_name.into(),
            }],
            starred: false,
            note: String::new(),
            color: RowColor::None,
            replayed_from: None,
        }))
    } else {
        None
    };

    match state.connector.connect_tcp(host.clone(), port, upstream).await {
        Ok((mut upstream_tcp, meta)) => {
            if let Some(id) = record_id {
                state.store.update_record(id, |r| {
                    r.timing.tcp_ms = Some(meta.tcp_ms);
                    r.timing.via_upstream = meta.via_upstream;
                    r.state = RecordState::Streaming;
                });
            }
            let copied = tokio::io::copy_bidirectional(&mut client_io, &mut upstream_tcp).await;
            let total_ms = started.elapsed().as_secs_f64() * 1000.0;
            if let Ok((tx, rx)) = copied {
                state.store.add_io_bytes(tx, rx);
                if let Some(id) = record_id {
                    state.store.update_record(id, |r| {
                        r.state = RecordState::Completed;
                        r.timing.total_ms = Some(total_ms);
                        r.response = Some(ResponsePart {
                            status: 200,
                            reason: "Tunnel Established".into(),
                            http_version: "TLS".into(),
                            headers: vec![],
                            body: BodyRef::Empty,
                            content_type: None,
                            content_encoding: None,
                            raw_size: rx as usize,
                            body_kind: BodyKind::Empty,
                        });
                    });
                }
            } else if let Some(id) = record_id {
                state.store.update_record(id, |r| {
                    r.state = RecordState::Completed;
                    r.timing.total_ms = Some(total_ms);
                });
            }
        }
        Err(err) => {
            let (kind, hint) = classify_connect_error(&err.to_string(), false);
            if let Some(id) = record_id {
                state.store.update_record(id, |r| {
                    r.protocol = Protocol::Failed;
                    r.state = RecordState::Failed;
                    r.timing.total_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
                    r.failure = Some(FailureInfo {
                        kind,
                        message: err.to_string(),
                        hint,
                    });
                });
            }
        }
    }
}

async fn run_mitm_tls<I>(
    state: Arc<ProxyRuntimeState>,
    client_io: I,
    host: String,
    port: u16,
    peer_addr: SocketAddr,
    process: Option<ProcessInfo>,
) where
    I: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let server_cfg = match state.ca.server_config_for_host(&host) {
        Ok(cfg) => cfg,
        Err(err) => {
            record_handshake_failure(
                &state,
                &host,
                port,
                peer_addr,
                process,
                FailureKind::Other,
                format!("Failed to mint leaf certificate for {host}: {err}"),
                "Check Tapline Root CA status in Settings.".into(),
            );
            return;
        }
    };

    let acceptor = TlsAcceptor::from(server_cfg);
    let tls_stream = match acceptor.accept(client_io).await {
        Ok(s) => s,
        Err(err) => {
            record_handshake_failure(
                &state,
                &host,
                port,
                peer_addr,
                process,
                FailureKind::TlsClientRejected,
                format!("Client TLS handshake rejected: {err}"),
                "Client does not trust Tapline Root CA or enforces SSL Pinning. Install the Root CA or click 'Bypass SSL' for this host.".into(),
            );
            return;
        }
    };

    let io = TokioIo::new(tls_stream);
    let svc_state = state.clone();
    let default_authority = if port == 443 {
        host.clone()
    } else {
        format!("{host}:{port}")
    };

    let service = service_fn(move |req: Request<Incoming>| {
        let st = svc_state.clone();
        let auth = default_authority.clone();
        let proc_info = process.clone();
        async move { handle_http_request(st, req, "https", Some(auth), peer_addr, proc_info).await }
    });

    let builder = AutoServerBuilder::new(TokioExecutor::new());
    let _ = builder.serve_connection_with_upgrades(io, service).await;
}

#[allow(clippy::too_many_arguments)]
fn record_handshake_failure(
    state: &ProxyRuntimeState,
    host: &str,
    port: u16,
    peer_addr: SocketAddr,
    process: Option<ProcessInfo>,
    kind: FailureKind,
    message: String,
    hint: String,
) {
    if !state.is_recording() {
        return;
    }
    state.store.insert_record(TrafficRecord {
        id: 0,
        session_id: 0,
        started_at: Utc::now(),
        protocol: Protocol::Failed,
        state: RecordState::Failed,
        process,
        client_addr: peer_addr.to_string(),
        request: RequestPart {
            method: "TLS".into(),
            scheme: "https".into(),
            host: host.to_string(),
            port,
            path_and_query: "(TLS Handshake)".into(),
            url: format!("https://{host}:{port}"),
            http_version: "TLS".into(),
            headers: vec![],
            body: BodyRef::Empty,
            content_type: None,
            content_encoding: None,
            raw_size: 0,
        },
        response: None,
        timing: TimingBreakdown::default(),
        failure: Some(FailureInfo {
            kind,
            message,
            hint,
        }),
        sse_events: vec![],
        ws_frames: vec![],
        rule_hits: vec![],
        starred: false,
        note: String::new(),
        color: RowColor::Red,
        replayed_from: None,
    });
}

async fn handle_http_request(
    state: Arc<ProxyRuntimeState>,
    mut req: Request<Incoming>,
    default_scheme: &str,
    default_authority: Option<String>,
    peer_addr: SocketAddr,
    process: Option<ProcessInfo>,
) -> Result<Response<ProxyBoxBody>, hyper::Error> {
    // 0. Built-in Mobile Certificate Download Portal (http://tapline.cert or direct http://<IP>:<port>/cert)
    if is_portal_request(&req, default_authority.as_deref()) {
        state.note_lan_device_seen(peer_addr);
        return Ok(serve_portal_request(&state, &req, peer_addr));
    }

    // 0.5. LAN device approval gate for actual proxied requests
    if !state.check_or_enqueue_lan_client(peer_addr) {
        let ip_str = peer_addr.ip().to_string();
        return Ok(render_lan_approval_pending_response(&ip_str));
    }

    let started = Instant::now();
    let method_str = req.method().as_str().to_string();
    let http_version = version_label(req.version());
    let is_ws_upgrade = is_websocket_upgrade(req.headers());

    // Resolve full target URL
    let uri = req.uri().clone();
    let scheme = uri
        .scheme_str()
        .unwrap_or(default_scheme)
        .to_ascii_lowercase();
    let host_header = req
        .headers()
        .get(http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let authority = if let Some(connect_auth) = default_authority {
        connect_auth
    } else {
        uri.authority()
            .map(|a| a.to_string())
            .or(host_header)
            .unwrap_or_else(|| "unknown".into())
    };
    let default_port = if scheme == "https" { 443 } else { 80 };
    let (mut host, mut port) = split_host_port(&authority, default_port);
    let mut path_and_query = uri
        .path_and_query()
        .map(|pq| pq.as_str().to_string())
        .unwrap_or_else(|| "/".into());
    let mut target_scheme = scheme.clone();
    let mut full_url = build_url(&target_scheme, &host, port, &path_and_query);

    let mut req_headers = extract_headers(req.headers());
    let req_ct = header_ci(&req_headers, "content-type");
    let req_ce = header_ci(&req_headers, "content-encoding");

    // Preserve client upgrade future before consuming body if WebSocket
    let client_upgrade = if is_ws_upgrade {
        Some(hyper::upgrade::on(&mut req))
    } else {
        None
    };

    let req_body_bytes = if is_ws_upgrade {
        Bytes::new()
    } else {
        match req.into_body().collect().await {
            Ok(col) => col.to_bytes(),
            Err(_) => Bytes::new(),
        }
    };
    state.store.add_io_bytes(req_body_bytes.len() as u64, 0);

    let mut rule_hits: Vec<RuleHit> = Vec::new();
    let mut effective_body = req_body_bytes.clone();

    // 1. Insert pending record immediately so user sees in-flight requests live
    let recording = state.is_recording();
    let record_id = if recording {
        let body_ref = state.store.bodies.store(req_body_bytes.clone());
        Some(state.store.insert_record(TrafficRecord {
            id: 0,
            session_id: 0,
            started_at: Utc::now(),
            protocol: if is_ws_upgrade {
                Protocol::WebSocket
            } else if http_version == "HTTP/2" {
                Protocol::Http2
            } else {
                Protocol::Http1
            },
            state: RecordState::Pending,
            process,
            client_addr: peer_addr.to_string(),
            request: RequestPart {
                method: method_str.clone(),
                scheme: target_scheme.clone(),
                host: host.clone(),
                port,
                path_and_query: path_and_query.clone(),
                url: full_url.clone(),
                http_version: http_version.clone(),
                headers: req_headers.clone(),
                body: body_ref,
                content_type: req_ct.clone(),
                content_encoding: req_ce.clone(),
                raw_size: req_body_bytes.len(),
            },
            response: None,
            timing: TimingBreakdown::default(),
            failure: None,
            sse_events: vec![],
            ws_frames: vec![],
            rule_hits: vec![],
            starred: false,
            note: String::new(),
            color: RowColor::None,
            replayed_from: None,
        }))
    } else {
        None
    };

    // 1.5. Check Block Rules (return synthetic error/empty response immediately)
    let block_rule = state
        .config
        .read()
        .rules
        .match_block(&method_str, &full_url)
        .cloned();
    if let Some(rule) = block_rule {
        rule_hits.push(RuleHit {
            kind: "Block".into(),
            rule_name: rule.name.clone(),
        });
        let status = StatusCode::from_u16(rule.status_code).unwrap_or(StatusCode::FORBIDDEN);
        let body_bytes = Bytes::from(rule.body.clone().into_bytes());
        let ct = if rule.body.trim_start().starts_with('{') || rule.body.trim_start().starts_with('[') {
            "application/json; charset=utf-8"
        } else {
            "text/plain; charset=utf-8"
        };
        if let Some(id) = record_id {
            let body_ref = state.store.bodies.store(body_bytes.clone());
            let body_kind = detect_body_kind(Some(ct), &body_bytes);
            let total_ms = started.elapsed().as_secs_f64() * 1000.0;
            state.store.update_record(id, |r| {
                r.state = RecordState::Completed;
                r.rule_hits = rule_hits.clone();
                r.timing.total_ms = Some(total_ms);
                r.response = Some(ResponsePart {
                    status: status.as_u16(),
                    reason: status.canonical_reason().unwrap_or("Blocked").to_string(),
                    http_version: "HTTP/1.1".into(),
                    headers: vec![
                        HeaderEntry::new("Content-Type", ct),
                        HeaderEntry::new("X-Tapline-Rule", &rule.name),
                    ],
                    body: body_ref,
                    content_type: Some(ct.to_string()),
                    content_encoding: None,
                    raw_size: body_bytes.len(),
                    body_kind,
                });
            });
        }
        return Ok(Response::builder()
            .status(status)
            .header("Content-Type", ct)
            .header("X-Tapline-Rule", rule.name)
            .body(full_box(body_bytes))
            .unwrap());
    }

    // 2. Check Map Local
    let map_local = state
        .config
        .read()
        .rules
        .match_map_local(&method_str, &full_url)
        .cloned();
    if let Some(rule) = map_local {
        rule_hits.push(RuleHit {
            kind: "Map Local".into(),
            rule_name: rule.name.clone(),
        });
        let resp = serve_map_local(&state, &rule, &path_and_query, record_id, started, rule_hits);
        return Ok(resp);
    }

    // 3. Check Map Remote
    let map_remote = state
        .config
        .read()
        .rules
        .match_map_remote(&method_str, &full_url)
        .cloned();
    if let Some(rule) = map_remote {
        rule_hits.push(RuleHit {
            kind: "Map Remote".into(),
            rule_name: rule.name.clone(),
        });
        target_scheme = rule.target_scheme.clone();
        host = rule.target_host.clone();
        port = rule.target_port;
        if let Some(prefix) = &rule.target_path_prefix
            && !prefix.is_empty()
        {
            path_and_query = format!("{}{}", prefix.trim_end_matches('/'), path_and_query);
        }
        if !rule.preserve_host_header {
            let new_host_hdr = if (target_scheme == "https" && port == 443)
                || (target_scheme == "http" && port == 80)
            {
                host.clone()
            } else {
                format!("{host}:{port}")
            };
            apply_rewrite_to_headers(
                &mut req_headers,
                &RewriteAction::SetHeader {
                    name: "Host".into(),
                    value: new_host_hdr,
                },
            );
        }
        full_url = build_url(&target_scheme, &host, port, &path_and_query);
    }

    // 4. Apply Request Rewrites
    let req_rewrites: Vec<RewriteRule> = state
        .config
        .read()
        .rules
        .matching_rewrites(&method_str, &full_url, RewriteTarget::Request)
        .into_iter()
        .cloned()
        .collect();
    for rw in &req_rewrites {
        let mut changed = apply_rewrite_to_headers(&mut req_headers, &rw.action);
        if let RewriteAction::SetQueryParam { name, value } = &rw.action
            && let Ok(mut parsed) = url::Url::parse(&full_url)
        {
            let existing: Vec<(String, String)> = parsed
                .query_pairs()
                .filter(|(k, _)| k != name)
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
            {
                let mut qp = parsed.query_pairs_mut();
                qp.clear();
                for (k, v) in existing {
                    qp.append_pair(&k, &v);
                }
                qp.append_pair(name, value);
            }
            path_and_query = match parsed.query() {
                Some(q) => format!("{}?{q}", parsed.path()),
                None => parsed.path().to_string(),
            };
            full_url = parsed.to_string();
            changed = true;
        }
        if !effective_body.is_empty()
            && let Ok(text) = std::str::from_utf8(&effective_body)
            && let Some(updated) = apply_rewrite_to_body(text, &rw.action)
        {
            effective_body = Bytes::from(updated.into_bytes());
            changed = true;
        }
        if changed {
            rule_hits.push(RuleHit {
                kind: "Rewrite".into(),
                rule_name: rw.name.clone(),
            });
        }
    }

    // 5. Request Breakpoint
    let req_bp = state
        .config
        .read()
        .rules
        .match_breakpoint(&method_str, &full_url, BreakpointPhase::Request)
        .cloned();
    if let Some(bp) = req_bp
        && let Some(id) = record_id
    {
        rule_hits.push(RuleHit {
            kind: "Breakpoint".into(),
            rule_name: bp.name.clone(),
        });
        state.store.update_record(id, |r| {
            r.state = RecordState::Paused;
            r.rule_hits = rule_hits.clone();
        });
        let dec_text = decode_body(effective_body.clone(), req_ct.as_deref(), req_ce.as_deref())
            .text
            .unwrap_or_default();
        let decision = state
            .breakpoints
            .pause(
                id,
                bp.name.clone(),
                BreakpointPhase::Request,
                method_str.clone(),
                full_url.clone(),
                None,
                req_headers.clone(),
                dec_text,
            )
            .await;
        match decision {
            BreakpointDecision::Abort => {
                mark_failure(
                    &state,
                    record_id,
                    FailureKind::Other,
                    "Aborted at Request Breakpoint".into(),
                    "Request was aborted manually in the Breakpoint bar.".into(),
                    started,
                );
                return Ok(error_response(
                    StatusCode::BAD_GATEWAY,
                    "Aborted by Tapline Breakpoint",
                ));
            }
            BreakpointDecision::MockResponse {
                status,
                headers,
                body,
            } => {
                let bytes = Bytes::from(body);
                return Ok(finalize_synthetic_response(
                    &state, record_id, status, headers, bytes, started, rule_hits,
                ));
            }
            BreakpointDecision::ResumeModified { headers, body, .. } => {
                req_headers = headers;
                effective_body = Bytes::from(body);
                req_headers.retain(|h| !h.name.eq_ignore_ascii_case("content-encoding"));
            }
            BreakpointDecision::ResumeOriginal => {}
        }
        state
            .store
            .update_record(id, |r| r.state = RecordState::Pending);
    }

    // 6. Optional per-host Throttling (latency)
    let throttle = state.config.read().rules.match_throttle(&host).cloned();
    if let Some(th) = &throttle
        && th.latency_ms > 0
    {
        rule_hits.push(RuleHit {
            kind: "Throttle".into(),
            rule_name: th.name.clone(),
        });
        tokio::time::sleep(Duration::from_millis(th.latency_ms)).await;
    }

    // 7. Connect upstream (with optional Host override)
    let (connect_host, upstream, allow_insecure, strip_alt_svc) = {
        let cfg = state.config.read();
        let det = state.detected_upstream.read();
        let mapped_host = cfg
            .rules
            .host_overrides
            .iter()
            .find(|(from, _)| wildcard_match(from, &host))
            .map(|(_, to)| to.clone())
            .unwrap_or_else(|| host.clone());
        let up = resolve_upstream_for_host(&cfg.upstream, det.as_ref(), &mapped_host);
        let insecure = cfg
            .insecure_upstream_hosts
            .iter()
            .any(|p| wildcard_match(p, &host));
        (mapped_host, up, insecure, cfg.strip_alt_svc)
    };

    // Build outgoing hyper request (tailored cleanly for HTTP/1.1 vs HTTP/2 upstream)
    let build_upstream_req = |use_h2: bool| -> Result<Request<Full<Bytes>>, http::Error> {
        let out_uri = if use_h2 {
            full_url.clone()
        } else {
            path_and_query.clone()
        };
        let mut out_req_builder = Request::builder()
            .method(Method::from_bytes(method_str.as_bytes()).unwrap_or(Method::GET))
            .uri(&out_uri);
        for h in &req_headers {
            let lower = h.name.to_ascii_lowercase();
            if lower == "proxy-connection"
                || lower == "proxy-authorization"
                || lower == "content-length"
                || h.name.starts_with(':')
            {
                continue;
            }
            if use_h2
                && matches!(
                    lower.as_str(),
                    "connection" | "keep-alive" | "transfer-encoding" | "upgrade" | "host" | "te"
                )
            {
                continue;
            }
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(h.name.as_bytes()),
                HeaderValue::from_str(&h.value),
            ) {
                out_req_builder = out_req_builder.header(name, val);
            }
        }
        if !use_h2
            && !req_headers
                .iter()
                .any(|h| h.name.eq_ignore_ascii_case("host"))
        {
            let hv = if (target_scheme == "https" && port == 443)
                || (target_scheme == "http" && port == 80)
            {
                host.clone()
            } else {
                format!("{host}:{port}")
            };
            if let Ok(val) = HeaderValue::from_str(&hv) {
                out_req_builder = out_req_builder.header(http::header::HOST, val);
            }
        }
        if !effective_body.is_empty() {
            out_req_builder = out_req_builder.header(
                http::header::CONTENT_LENGTH,
                effective_body.len().to_string(),
            );
        }
        out_req_builder.body(Full::new(effective_body.clone()))
    };

    // Send over HTTP/1.1 or HTTP/2 upstream
    let upstream_res = if target_scheme == "https" {
        let want_h2 = !is_ws_upgrade;
        match state
            .connector
            .connect_tls(connect_host.clone(), port, upstream, allow_insecure, want_h2)
            .await
        {
            Ok((tls, meta)) => {
                if let Some(id) = record_id {
                    state.store.update_record(id, |r| {
                        r.timing.tcp_ms = Some(meta.tcp_ms);
                        r.timing.tls_ms = meta.tls_ms;
                        r.timing.via_upstream = meta.via_upstream;
                    });
                }
                match build_upstream_req(meta.alpn_h2) {
                    Ok(out_req) => send_upstream_stream(tls, meta.alpn_h2, out_req).await,
                    Err(e) => Err(anyhow::anyhow!("Failed to build upstream request: {e}")),
                }
            }
            Err(e) => Err(e),
        }
    } else {
        match state
            .connector
            .connect_tcp(connect_host.clone(), port, upstream)
            .await
        {
            Ok((tcp, meta)) => {
                if let Some(id) = record_id {
                    state.store.update_record(id, |r| {
                        r.timing.tcp_ms = Some(meta.tcp_ms);
                        r.timing.via_upstream = meta.via_upstream;
                    });
                }
                match build_upstream_req(false) {
                    Ok(out_req) => send_upstream_stream(tcp, false, out_req).await,
                    Err(e) => Err(anyhow::anyhow!("Failed to build upstream request: {e}")),
                }
            }
            Err(e) => Err(e),
        }
    };

    let mut resp = match upstream_res {
        Ok(r) => r,
        Err(err) => {
            let (kind, hint) = classify_connect_error(&err.to_string(), target_scheme == "https");
            mark_failure(&state, record_id, kind, err.to_string(), hint, started);
            return Ok(error_response(
                StatusCode::BAD_GATEWAY,
                &format!("Tapline upstream error: {err}"),
            ));
        }
    };

    let ttfb_ms = started.elapsed().as_secs_f64() * 1000.0;
    let resp_status = resp.status();
    let resp_version = version_label(resp.version());
    let mut resp_headers = extract_headers(resp.headers());

    // Strip Alt-Svc to prevent HTTP/3 (QUIC) bypass on subsequent requests!
    if strip_alt_svc {
        resp_headers.retain(|h| !h.name.eq_ignore_ascii_case("alt-svc"));
    }

    let resp_ct = header_ci(&resp_headers, "content-type");
    let resp_ce = header_ci(&resp_headers, "content-encoding");

    // 8. WebSocket 101 Switching Protocols -> lossless bidirectional relay + RFC6455 frame tap
    if resp_status == StatusCode::SWITCHING_PROTOCOLS
        && let Some(client_up_fut) = client_upgrade
    {
        let server_up_fut = hyper::upgrade::on(&mut resp);
        if let Some(id) = record_id {
            state.store.update_record(id, |r| {
                r.protocol = Protocol::WebSocket;
                r.state = RecordState::Streaming;
                r.timing.ttfb_ms = Some(ttfb_ms);
                r.rule_hits = rule_hits.clone();
                r.response = Some(ResponsePart {
                    status: 101,
                    reason: "Switching Protocols".into(),
                    http_version: resp_version.clone(),
                    headers: resp_headers.clone(),
                    body: BodyRef::Empty,
                    content_type: resp_ct.clone(),
                    content_encoding: resp_ce.clone(),
                    raw_size: 0,
                    body_kind: BodyKind::Empty,
                });
            });
        }
        let store_ws = state.store.clone();
        tokio::spawn(async move {
            if let (Ok(c_up), Ok(s_up)) = tokio::join!(client_up_fut, server_up_fut) {
                if let Some(id) = record_id {
                    relay_websocket_with_tap(
                        TokioIo::new(c_up),
                        TokioIo::new(s_up),
                        store_ws.clone(),
                        id,
                        started,
                    )
                    .await;
                    store_ws.update_record(id, |r| {
                        r.state = RecordState::Completed;
                        r.timing.total_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
                    });
                } else {
                    let mut c = TokioIo::new(c_up);
                    let mut s = TokioIo::new(s_up);
                    let _ = tokio::io::copy_bidirectional(&mut c, &mut s).await;
                }
            }
        });
        let mut client_resp = Response::builder().status(StatusCode::SWITCHING_PROTOCOLS);
        for h in &resp_headers {
            if let (Ok(n), Ok(v)) = (
                HeaderName::from_bytes(h.name.as_bytes()),
                HeaderValue::from_str(&h.value),
            ) {
                client_resp = client_resp.header(n, v);
            }
        }
        return Ok(client_resp.body(full_box(Bytes::new())).unwrap());
    }

    // 9. SSE live streaming tap (zero buffering delay to client!)
    let is_sse = resp_ct
        .as_deref()
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/event-stream"));
    if is_sse {
        if let Some(id) = record_id {
            state.store.update_record(id, |r| {
                r.protocol = Protocol::Sse;
                r.state = RecordState::Streaming;
                r.timing.ttfb_ms = Some(ttfb_ms);
                r.rule_hits = rule_hits.clone();
                r.response = Some(ResponsePart {
                    status: resp_status.as_u16(),
                    reason: resp_status.canonical_reason().unwrap_or("").to_string(),
                    http_version: resp_version.clone(),
                    headers: resp_headers.clone(),
                    body: BodyRef::Empty,
                    content_type: resp_ct.clone(),
                    content_encoding: resp_ce.clone(),
                    raw_size: 0,
                    body_kind: BodyKind::Sse,
                });
            });
        }

        let (tx, rx) = mpsc::channel::<Result<Frame<Bytes>, hyper::Error>>(64);
        let mut incoming_body = resp.into_body();
        let store_sse = state.store.clone();
        let ce_clone = resp_ce.clone();

        tokio::spawn(async move {
            let mut parser = SseFeedParser::new();
            let mut full_raw = Vec::new();
            let mut total_rx: usize = 0;

            while let Some(next_frame) = incoming_body.frame().await {
                match next_frame {
                    Ok(frame) => {
                        if let Some(data) = frame.data_ref() {
                            total_rx += data.len();
                            store_sse.add_io_bytes(0, data.len() as u64);
                            if full_raw.len() < 8 * 1024 * 1024 {
                                full_raw.extend_from_slice(data);
                            }
                            if ce_clone.is_none() {
                                let elapsed = started.elapsed().as_millis() as u64;
                                let events = parser.push_chunk(data, elapsed);
                                if let Some(id) = record_id {
                                    store_sse.append_sse_events(id, events);
                                }
                            }
                        }
                        if tx.send(Ok(frame)).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        break;
                    }
                }
            }

            if let Some(id) = record_id {
                if ce_clone.is_some() {
                    // If SSE was gzip/br compressed, decode once finished so LLM view still works
                    let decoded = decode_body(
                        Bytes::from(full_raw.clone()),
                        Some("text/event-stream"),
                        ce_clone.as_deref(),
                    );
                    let mut p2 = SseFeedParser::new();
                    let mut evs = p2.push_chunk(
                        &decoded.decoded_bytes,
                        started.elapsed().as_millis() as u64,
                    );
                    if let Some(last) = p2.finish(started.elapsed().as_millis() as u64) {
                        evs.push(last);
                    }
                    store_sse.append_sse_events(id, evs);
                } else if let Some(last) = parser.finish(started.elapsed().as_millis() as u64) {
                    store_sse.append_sse_events(id, vec![last]);
                }
                let stored_body = store_sse.bodies.store(Bytes::from(full_raw));
                store_sse.update_record(id, |r| {
                    r.state = RecordState::Completed;
                    r.timing.total_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
                    if let Some(rp) = &mut r.response {
                        rp.raw_size = total_rx;
                        rp.body = stored_body;
                    }
                });
            }
        });

        let stream = futures_util_channel_stream(rx);
        let boxed = BodyExt::boxed(StreamBody::new(stream));
        let mut client_resp = Response::builder().status(resp_status);
        for h in &resp_headers {
            if h.name.eq_ignore_ascii_case("transfer-encoding") {
                continue;
            }
            if let (Ok(n), Ok(v)) = (
                HeaderName::from_bytes(h.name.as_bytes()),
                HeaderValue::from_str(&h.value),
            ) {
                client_resp = client_resp.header(n, v);
            }
        }
        return Ok(client_resp.body(boxed).unwrap());
    }

    // 10. Regular buffered response (supports Rewrite + Response Breakpoint + Throttle + Spill-to-Disk)
    let mut resp_bytes = match resp.into_body().collect().await {
        Ok(col) => col.to_bytes(),
        Err(_) => Bytes::new(),
    };
    state.store.add_io_bytes(0, resp_bytes.len() as u64);

    if let Some(th) = &throttle
        && th.downstream_kbps > 0
        && !resp_bytes.is_empty()
    {
        let delay_ms = ((resp_bytes.len() as f64) / (th.downstream_kbps as f64 * 128.0) * 1000.0)
            .min(10_000.0) as u64;
        if delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        }
    }

    let mut final_status = resp_status.as_u16();
    let mut final_ce = resp_ce.clone();

    // Apply Response Rewrites
    let resp_rewrites: Vec<RewriteRule> = state
        .config
        .read()
        .rules
        .matching_rewrites(&method_str, &full_url, RewriteTarget::Response)
        .into_iter()
        .cloned()
        .collect();
    for rw in &resp_rewrites {
        let mut changed = apply_rewrite_to_headers(&mut resp_headers, &rw.action);
        if let RewriteAction::SetStatus { status } = &rw.action {
            final_status = *status;
            changed = true;
        }
        if matches!(
            rw.action,
            RewriteAction::ReplaceBodyRegex { .. } | RewriteAction::SetJsonPath { .. }
        ) {
            let decoded = decode_body(resp_bytes.clone(), resp_ct.as_deref(), final_ce.as_deref());
            if let Some(text) = decoded.text
                && let Some(updated) = apply_rewrite_to_body(&text, &rw.action)
            {
                resp_bytes = Bytes::from(updated.into_bytes());
                final_ce = None;
                resp_headers.retain(|h| {
                    !h.name.eq_ignore_ascii_case("content-encoding")
                        && !h.name.eq_ignore_ascii_case("content-length")
                });
                changed = true;
            }
        }
        if changed {
            rule_hits.push(RuleHit {
                kind: "Rewrite".into(),
                rule_name: rw.name.clone(),
            });
        }
    }

    // Response Breakpoint
    let resp_bp = state
        .config
        .read()
        .rules
        .match_breakpoint(&method_str, &full_url, BreakpointPhase::Response)
        .cloned();
    if let Some(bp) = resp_bp
        && let Some(id) = record_id
    {
        rule_hits.push(RuleHit {
            kind: "Breakpoint".into(),
            rule_name: bp.name.clone(),
        });
        state.store.update_record(id, |r| {
            r.state = RecordState::Paused;
            r.rule_hits = rule_hits.clone();
        });
        let decoded = decode_body(resp_bytes.clone(), resp_ct.as_deref(), final_ce.as_deref());
        let decision = state
            .breakpoints
            .pause(
                id,
                bp.name.clone(),
                BreakpointPhase::Response,
                method_str.clone(),
                full_url.clone(),
                Some(final_status),
                resp_headers.clone(),
                decoded.pretty_text.or(decoded.text).unwrap_or_default(),
            )
            .await;
        match decision {
            BreakpointDecision::Abort => {
                mark_failure(
                    &state,
                    record_id,
                    FailureKind::Other,
                    "Aborted at Response Breakpoint".into(),
                    "Response was aborted manually in the Breakpoint bar.".into(),
                    started,
                );
                return Ok(error_response(
                    StatusCode::BAD_GATEWAY,
                    "Aborted by Tapline Breakpoint",
                ));
            }
            BreakpointDecision::ResumeModified {
                status,
                headers,
                body,
            } => {
                if let Some(s) = status {
                    final_status = s;
                }
                resp_headers = headers;
                resp_bytes = Bytes::from(body);
                final_ce = None;
                resp_headers.retain(|h| {
                    !h.name.eq_ignore_ascii_case("content-encoding")
                        && !h.name.eq_ignore_ascii_case("content-length")
                });
            }
            BreakpointDecision::MockResponse {
                status,
                headers,
                body,
            } => {
                final_status = status;
                resp_headers = headers;
                resp_bytes = Bytes::from(body);
                final_ce = None;
            }
            BreakpointDecision::ResumeOriginal => {}
        }
    }

    let total_ms = started.elapsed().as_secs_f64() * 1000.0;
    let decoded_probe = decode_body(resp_bytes.clone(), resp_ct.as_deref(), final_ce.as_deref());
    let body_kind = decoded_probe.kind;
    let highlight = state
        .config
        .read()
        .rules
        .match_highlight(&full_url, Some(final_status));

    if let Some(id) = record_id {
        let body_ref = state.store.bodies.store(resp_bytes.clone());
        let status_code_obj = StatusCode::from_u16(final_status).unwrap_or(StatusCode::OK);
        state.store.update_record(id, |r| {
            r.state = RecordState::Completed;
            r.timing.ttfb_ms = Some(ttfb_ms);
            r.timing.total_ms = Some(total_ms);
            r.rule_hits = rule_hits.clone();
            if highlight != RowColor::None {
                r.color = highlight;
            }
            r.response = Some(ResponsePart {
                status: final_status,
                reason: status_code_obj.canonical_reason().unwrap_or("").to_string(),
                http_version: resp_version.clone(),
                headers: resp_headers.clone(),
                body: body_ref,
                content_type: resp_ct.clone(),
                content_encoding: final_ce.clone(),
                raw_size: resp_bytes.len(),
                body_kind,
            });
        });
    }

    let mut out_resp =
        Response::builder().status(StatusCode::from_u16(final_status).unwrap_or(StatusCode::OK));
    for h in &resp_headers {
        if h.name.eq_ignore_ascii_case("transfer-encoding")
            || h.name.eq_ignore_ascii_case("content-length")
        {
            continue;
        }
        if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(h.name.as_bytes()),
            HeaderValue::from_str(&h.value),
        ) {
            out_resp = out_resp.header(n, v);
        }
    }
    out_resp = out_resp.header(http::header::CONTENT_LENGTH, resp_bytes.len().to_string());
    Ok(out_resp.body(full_box(resp_bytes)).unwrap())
}

async fn send_upstream_stream<S>(
    stream: S,
    use_h2: bool,
    req: Request<Full<Bytes>>,
) -> Result<Response<Incoming>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let io = TokioIo::new(stream);
    if use_h2 {
        let (mut sender, conn) =
            hyper::client::conn::http2::handshake(TokioExecutor::new(), io).await?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let resp = sender.send_request(req).await?;
        Ok(resp)
    } else {
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await?;
        tokio::spawn(async move {
            let _ = conn.with_upgrades().await;
        });
        let resp = sender.send_request(req).await?;
        Ok(resp)
    }
}

fn serve_map_local(
    state: &ProxyRuntimeState,
    rule: &MapLocalRule,
    path_and_query: &str,
    record_id: Option<RecordId>,
    started: Instant,
    rule_hits: Vec<RuleHit>,
) -> Response<ProxyBoxBody> {
    let target_file = if rule.local_path.is_dir() {
        let rel = path_and_query
            .split('?')
            .next()
            .unwrap_or("")
            .trim_start_matches('/');
        rule.local_path.join(rel)
    } else {
        rule.local_path.clone()
    };

    let (status, bytes, ct) = match fs::read(&target_file) {
        Ok(data) => {
            let ct = rule
                .content_type
                .clone()
                .unwrap_or_else(|| guess_mime(&target_file));
            (rule.status_code, Bytes::from(data), ct)
        }
        Err(e) => (
            404,
            Bytes::from(format!(
                "Tapline Map Local file not found ({}): {e}",
                target_file.display()
            )),
            "text/plain; charset=utf-8".to_string(),
        ),
    };

    let mut headers = vec![
        HeaderEntry::new("Content-Type", ct),
        HeaderEntry::new("X-Tapline-Rule", format!("MapLocal:{}", rule.name)),
    ];
    headers.extend(rule.extra_headers.clone());

    finalize_synthetic_response(state, record_id, status, headers, bytes, started, rule_hits)
}

fn finalize_synthetic_response(
    state: &ProxyRuntimeState,
    record_id: Option<RecordId>,
    status: u16,
    headers: Vec<HeaderEntry>,
    bytes: Bytes,
    started: Instant,
    rule_hits: Vec<RuleHit>,
) -> Response<ProxyBoxBody> {
    let ct = header_ci(&headers, "content-type");
    let body_kind = detect_body_kind(ct.as_deref(), &bytes);
    let total_ms = started.elapsed().as_secs_f64() * 1000.0;
    let sc = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);

    if let Some(id) = record_id {
        let body_ref = state.store.bodies.store(bytes.clone());
        state.store.update_record(id, |r| {
            r.state = RecordState::Completed;
            r.timing.ttfb_ms = Some(total_ms);
            r.timing.total_ms = Some(total_ms);
            r.rule_hits = rule_hits;
            r.response = Some(ResponsePart {
                status,
                reason: sc.canonical_reason().unwrap_or("").to_string(),
                http_version: "HTTP/1.1".into(),
                headers: headers.clone(),
                body: body_ref,
                content_type: ct.clone(),
                content_encoding: None,
                raw_size: bytes.len(),
                body_kind,
            });
        });
    }

    let mut builder = Response::builder().status(sc);
    for h in &headers {
        if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(h.name.as_bytes()),
            HeaderValue::from_str(&h.value),
        ) {
            builder = builder.header(n, v);
        }
    }
    builder = builder.header(http::header::CONTENT_LENGTH, bytes.len().to_string());
    builder.body(full_box(bytes)).unwrap()
}

fn mark_failure(
    state: &ProxyRuntimeState,
    record_id: Option<RecordId>,
    kind: FailureKind,
    message: String,
    hint: String,
    started: Instant,
) {
    if let Some(id) = record_id {
        state.store.update_record(id, |r| {
            r.protocol = Protocol::Failed;
            r.state = RecordState::Failed;
            r.timing.total_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
            r.failure = Some(FailureInfo {
                kind,
                message,
                hint,
            });
            r.color = RowColor::Red;
        });
    }
}

fn classify_connect_error(msg: &str, is_tls: bool) -> (FailureKind, String) {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        (
            FailureKind::ConnectTimeout,
            "Target or upstream proxy did not respond in time. Check Upstream Proxy / Clash TUN settings.".into(),
        )
    } else if lower.contains("dns")
        || lower.contains("no such host")
        || lower.contains("failed to lookup")
    {
        (
            FailureKind::DnsError,
            "Domain could not be resolved. Check DNS or configure Upstream Proxy.".into(),
        )
    } else if lower.contains("refused") {
        (
            FailureKind::UpstreamRefused,
            "Connection refused by target or upstream proxy. Verify the target port or upstream proxy is running.".into(),
        )
    } else if is_tls
        && (lower.contains("cert")
            || lower.contains("tls")
            || lower.contains("handshake")
            || lower.contains("invalid"))
    {
        (
            FailureKind::TlsUpstreamError,
            "Upstream TLS certificate verification failed (Tapline rejects invalid certs by default). Add host to Insecure Dev Hosts or Bypass SSL if intended.".into(),
        )
    } else if lower.contains("proxy") || lower.contains("socks5") {
        (
            FailureKind::ProxyError,
            "Upstream proxy rejected the tunnel. Verify Upstream Proxy host, port, and credentials.".into(),
        )
    } else {
        (
            FailureKind::Other,
            "Check network connectivity, upstream proxy chain, or bypass list.".into(),
        )
    }
}

struct MpscFrameStream(mpsc::Receiver<Result<Frame<Bytes>, hyper::Error>>);

impl futures_core::Stream for MpscFrameStream {
    type Item = Result<Frame<Bytes>, hyper::Error>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

fn futures_util_channel_stream(
    rx: mpsc::Receiver<Result<Frame<Bytes>, hyper::Error>>,
) -> MpscFrameStream {
    MpscFrameStream(rx)
}

fn full_box(bytes: Bytes) -> ProxyBoxBody {
    Full::new(bytes)
        .map_err(|never| match never {})
        .boxed()
}

fn error_response(status: StatusCode, msg: &str) -> Response<ProxyBoxBody> {
    Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(full_box(Bytes::from(msg.to_string())))
        .unwrap()
}

fn split_host_port(authority: &str, default_port: u16) -> (String, u16) {
    let trimmed = authority.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some((ip, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(default_port);
            return (ip.to_string(), port);
        }
    }
    if let Some((h, p)) = trimmed.rsplit_once(':')
        && let Ok(port) = p.parse::<u16>()
    {
        return (h.to_string(), port);
    }
    (trimmed.to_string(), default_port)
}

fn build_url(scheme: &str, host: &str, port: u16, path_and_query: &str) -> String {
    let is_default = (scheme == "https" && port == 443) || (scheme == "http" && port == 80);
    let path = if path_and_query.starts_with('/') {
        path_and_query.to_string()
    } else {
        format!("/{path_and_query}")
    };
    if is_default {
        format!("{scheme}://{host}{path}")
    } else {
        format!("{scheme}://{host}:{port}{path}")
    }
}

fn extract_headers(map: &HeaderMap) -> Vec<HeaderEntry> {
    map.iter()
        .map(|(k, v)| HeaderEntry::new(k.as_str(), v.to_str().unwrap_or("<binary>")))
        .collect()
}

fn header_ci(headers: &[HeaderEntry], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.clone())
}

fn version_label(v: Version) -> String {
    match v {
        Version::HTTP_09 => "HTTP/0.9".into(),
        Version::HTTP_10 => "HTTP/1.0".into(),
        Version::HTTP_11 => "HTTP/1.1".into(),
        Version::HTTP_2 => "HTTP/2".into(),
        Version::HTTP_3 => "HTTP/3".into(),
        _ => "HTTP".into(),
    }
}

fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get(http::header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

fn guess_mime(path: &std::path::Path) -> String {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("json") => "application/json; charset=utf-8",
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("xml") => "application/xml; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "text/plain; charset=utf-8",
    }
    .to_string()
}

struct ConnectionGuard(Arc<TrafficStore>);

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.0.dec_connections();
    }
}
