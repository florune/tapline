use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, anyhow};
use bytes::Bytes;
use chrono::Utc;
use http::{HeaderName, HeaderValue, Method, Request};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tapline_core::body::decode_body;
use tapline_core::rules::wildcard_match;
use tapline_core::*;

use crate::mitm::ProxyRuntimeState;
use crate::upstream::resolve_upstream_for_host;

#[derive(Debug, Clone)]
pub struct ReplayRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<HeaderEntry>,
    pub body: Bytes,
    pub source_record_id: Option<RecordId>,
}

pub async fn replay_once(state: Arc<ProxyRuntimeState>, req: ReplayRequest) -> Result<RecordId> {
    let parsed = url::Url::parse(&req.url).map_err(|e| anyhow!("Invalid URL: {e}"))?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow!("Missing host in URL"))?
        .to_string();
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| anyhow!("Missing port in URL"))?;
    let path_and_query = match parsed.query() {
        Some(q) => format!("{}?{q}", parsed.path()),
        None => parsed.path().to_string(),
    };

    let started = Instant::now();
    let req_ct = req
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.clone());

    let record_id = state.store.insert_record(TrafficRecord {
        id: 0,
        session_id: 0,
        started_at: Utc::now(),
        protocol: Protocol::Http1,
        state: RecordState::Pending,
        process: Some(ProcessInfo {
            pid: std::process::id(),
            name: "Tapline Replay".into(),
            path: None,
        }),
        client_addr: "replay".into(),
        request: RequestPart {
            method: req.method.clone(),
            scheme: scheme.clone(),
            host: host.clone(),
            port,
            path_and_query: path_and_query.clone(),
            url: req.url.clone(),
            http_version: "HTTP/1.1".into(),
            headers: req.headers.clone(),
            body: state.store.bodies.store(req.body.clone()),
            content_type: req_ct,
            content_encoding: None,
            raw_size: req.body.len(),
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
        replayed_from: req.source_record_id,
    });

    let (upstream, allow_insecure) = {
        let cfg = state.config.read();
        let det = state.detected_upstream.read();
        let up = resolve_upstream_for_host(&cfg.upstream, det.as_ref(), &host);
        let ins = cfg
            .insecure_upstream_hosts
            .iter()
            .any(|p| wildcard_match(p, &host));
        (up, ins)
    };

    let build_req = |use_h2: bool| -> Result<Request<Full<Bytes>>> {
        let uri = if use_h2 {
            req.url.clone()
        } else {
            path_and_query.clone()
        };
        let mut builder = Request::builder()
            .method(Method::from_bytes(req.method.as_bytes()).unwrap_or(Method::GET))
            .uri(&uri);
        for h in &req.headers {
            let lower = h.name.to_ascii_lowercase();
            if lower == "content-length" || lower == "host" || h.name.starts_with(':') {
                continue;
            }
            if use_h2
                && matches!(
                    lower.as_str(),
                    "connection" | "keep-alive" | "transfer-encoding" | "upgrade" | "te"
                )
            {
                continue;
            }
            if let (Ok(n), Ok(v)) = (
                HeaderName::from_bytes(h.name.as_bytes()),
                HeaderValue::from_str(&h.value),
            ) {
                builder = builder.header(n, v);
            }
        }
        if !use_h2 {
            let host_hdr = if (scheme == "https" && port == 443) || (scheme == "http" && port == 80)
            {
                host.clone()
            } else {
                format!("{host}:{port}")
            };
            builder = builder.header(http::header::HOST, host_hdr);
        }
        if !req.body.is_empty() {
            builder = builder.header(http::header::CONTENT_LENGTH, req.body.len().to_string());
        }
        Ok(builder.body(Full::new(req.body.clone()))?)
    };

    let send_res = if scheme == "https" {
        match state
            .connector
            .connect_tls(host.clone(), port, upstream, allow_insecure, true)
            .await
        {
            Ok((tls, meta)) => {
                state.store.update_record(record_id, |r| {
                    r.timing.tcp_ms = Some(meta.tcp_ms);
                    r.timing.tls_ms = meta.tls_ms;
                    r.timing.via_upstream = meta.via_upstream;
                });
                let hyper_req = build_req(meta.alpn_h2)?;
                let io = TokioIo::new(tls);
                if meta.alpn_h2 {
                    let (mut sender, conn) =
                        hyper::client::conn::http2::handshake(TokioExecutor::new(), io).await?;
                    tokio::spawn(async move {
                        let _ = conn.await;
                    });
                    sender
                        .send_request(hyper_req)
                        .await
                        .map_err(anyhow::Error::from)
                } else {
                    let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await?;
                    tokio::spawn(async move {
                        let _ = conn.await;
                    });
                    sender
                        .send_request(hyper_req)
                        .await
                        .map_err(anyhow::Error::from)
                }
            }
            Err(e) => Err(e),
        }
    } else {
        match state.connector.connect_tcp(host.clone(), port, upstream).await {
            Ok((tcp, meta)) => {
                state.store.update_record(record_id, |r| {
                    r.timing.tcp_ms = Some(meta.tcp_ms);
                    r.timing.via_upstream = meta.via_upstream;
                });
                let hyper_req = build_req(false)?;
                let io = TokioIo::new(tcp);
                let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await?;
                tokio::spawn(async move {
                    let _ = conn.await;
                });
                sender
                    .send_request(hyper_req)
                    .await
                    .map_err(anyhow::Error::from)
            }
            Err(e) => Err(e),
        }
    };

    match send_res {
        Ok(resp) => {
            let ttfb_ms = started.elapsed().as_secs_f64() * 1000.0;
            let status = resp.status();
            let headers: Vec<HeaderEntry> = resp
                .headers()
                .iter()
                .map(|(k, v)| HeaderEntry::new(k.as_str(), v.to_str().unwrap_or("<binary>")))
                .collect();
            let ct = headers
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case("content-type"))
                .map(|h| h.value.clone());
            let ce = headers
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case("content-encoding"))
                .map(|h| h.value.clone());
            let bytes = resp.into_body().collect().await?.to_bytes();
            let decoded = decode_body(bytes.clone(), ct.as_deref(), ce.as_deref());
            let total_ms = started.elapsed().as_secs_f64() * 1000.0;

            let mut sse_events = Vec::new();
            if ct
                .as_deref()
                .is_some_and(|c| c.to_ascii_lowercase().contains("text/event-stream"))
            {
                let mut parser = SseFeedParser::new();
                sse_events = parser.push_chunk(&decoded.decoded_bytes, total_ms as u64);
                if let Some(last) = parser.finish(total_ms as u64) {
                    sse_events.push(last);
                }
            }

            let stored = state.store.bodies.store(bytes.clone());
            state.store.update_record(record_id, |r| {
                r.state = RecordState::Completed;
                if !sse_events.is_empty() {
                    r.protocol = Protocol::Sse;
                    r.sse_events = sse_events;
                }
                r.timing.ttfb_ms = Some(ttfb_ms);
                r.timing.total_ms = Some(total_ms);
                r.response = Some(ResponsePart {
                    status: status.as_u16(),
                    reason: status.canonical_reason().unwrap_or("").to_string(),
                    http_version: "HTTP/1.1".into(),
                    headers,
                    body: stored,
                    content_type: ct,
                    content_encoding: ce,
                    raw_size: bytes.len(),
                    body_kind: decoded.kind,
                });
            });
            Ok(record_id)
        }
        Err(e) => {
            state.store.update_record(record_id, |r| {
                r.protocol = Protocol::Failed;
                r.state = RecordState::Failed;
                r.timing.total_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
                r.failure = Some(FailureInfo {
                    kind: FailureKind::Other,
                    message: e.to_string(),
                    hint: "Replay request failed.".into(),
                });
            });
            Err(e)
        }
    }
}
