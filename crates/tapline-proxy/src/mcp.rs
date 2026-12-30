use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use bytes::Bytes;
use http::{Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tapline_core::body::{decode_body, redact_headers};
use tapline_core::diff::{DiffLine, DiffTag, diff_records};
use tapline_core::{
    FilterQuery, HeaderEntry, MapLocalRule, QuickFilter, RewriteAction, RewriteRule,
    RewriteTarget, SearchOptions, WsDirection, assemble_llm_stream,
};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::mitm::ProxyRuntimeState;
use crate::replay::{ReplayRequest, replay_once};

/// Local Streamable-HTTP MCP Server (JSON-RPC 2.0 on `127.0.0.1:<port>/mcp`).
/// Disabled by default; redacts sensitive headers/tokens automatically unless turned off.
pub struct McpServerHandle {
    pub listen_addr: SocketAddr,
    shutdown_tx: watch::Sender<bool>,
}

impl McpServerHandle {
    pub async fn start(state: Arc<ProxyRuntimeState>, port: u16) -> Result<Self> {
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let listener = TcpListener::bind(addr).await?;
        let listen_addr = listener.local_addr()?;
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        if let Ok((stream, _)) = accepted {
                            let st = state.clone();
                            tokio::spawn(async move {
                                let io = TokioIo::new(stream);
                                let svc = service_fn(move |req| handle_mcp_http(st.clone(), req));
                                let _ = hyper::server::conn::http1::Builder::new()
                                    .serve_connection(io, svc)
                                    .await;
                            });
                        }
                    }
                }
            }
        });

        Ok(Self {
            listen_addr,
            shutdown_tx,
        })
    }

    pub fn stop(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

async fn handle_mcp_http(
    state: Arc<ProxyRuntimeState>,
    req: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, hyper::Error> {
    let path = req.uri().path();
    if path == "/health" {
        return Ok(json_resp(
            StatusCode::OK,
            &json!({"status": "ok", "server": "tapline-mcp", "version": env!("CARGO_PKG_VERSION")}),
            None,
        ));
    }

    match *req.method() {
        Method::OPTIONS => {
            return Ok(Response::builder()
                .status(StatusCode::NO_CONTENT)
                .header("Access-Control-Allow-Origin", "*")
                .header("Access-Control-Allow-Methods", "POST, DELETE, OPTIONS")
                .header(
                    "Access-Control-Allow-Headers",
                    "Content-Type, Accept, Mcp-Session-Id, MCP-Protocol-Version",
                )
                .body(Full::new(Bytes::new()))
                .unwrap());
        }
        Method::DELETE => {
            return Ok(Response::builder()
                .status(StatusCode::OK)
                .body(Full::new(Bytes::new()))
                .unwrap());
        }
        Method::GET => {
            // Streamable HTTP spec: servers that don't offer a standalone GET SSE stream return 405.
            return Ok(Response::builder()
                .status(StatusCode::METHOD_NOT_ALLOWED)
                .header(http::header::ALLOW, "POST, DELETE, OPTIONS")
                .header(http::header::CONTENT_TYPE, "application/json")
                .body(Full::new(Bytes::from_static(
                    br#"{"error":"Use POST JSON-RPC 2.0 to /mcp"}"#,
                )))
                .unwrap());
        }
        Method::POST => {}
        _ => {
            return Ok(json_resp(
                StatusCode::METHOD_NOT_ALLOWED,
                &json!({"error": "POST JSON-RPC 2.0 to /mcp"}),
                None,
            ));
        }
    }

    let incoming_session_id = req
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let body = match req.into_body().collect().await {
        Ok(b) => b.to_bytes(),
        Err(_) => {
            return Ok(json_resp(
                StatusCode::BAD_REQUEST,
                &json!({"error": "Failed to read request body"}),
                None,
            ));
        }
    };
    let rpc: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return Ok(json_resp(
                StatusCode::BAD_REQUEST,
                &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}}),
                None,
            ));
        }
    };

    let has_id = rpc.get("id").is_some_and(|v| !v.is_null());
    let id = rpc.get("id").cloned().unwrap_or(Value::Null);
    let method = rpc.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = rpc.get("params").cloned().unwrap_or(json!({}));

    if method.starts_with("notifications/") || (!has_id && method == "initialized") {
        return Ok(Response::builder()
            .status(StatusCode::ACCEPTED)
            .body(Full::new(Bytes::new()))
            .unwrap());
    }

    let mut response_session_id = incoming_session_id;

    let response = match method {
        "initialize" => {
            let negotiated = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2025-03-26");
            response_session_id = Some(uuid::Uuid::new_v4().to_string());
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": negotiated,
                    "serverInfo": {
                        "name": "tapline-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    },
                    "capabilities": {
                        "tools": {}
                    }
                }
            })
        }
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": mcp_tool_definitions()
            }
        }),
        "tools/call" => {
            let tool_name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match execute_tool(state.clone(), tool_name, &args).await {
                Ok(val) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&val).unwrap_or_default()
                        }]
                    }
                }),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "isError": true,
                        "content": [{"type": "text", "text": msg}]
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("Method not found: {method}")}
        }),
    };

    Ok(json_resp(
        StatusCode::OK,
        &response,
        response_session_id.as_deref(),
    ))
}

fn mcp_tool_definitions() -> Value {
    json!([
        {
            "name": "get_session_overview",
            "description": "Get an overview of the active Tapline capture session: total/error counts, connected LAN mobile devices, top apps/processes, top hosts, and recent failed requests. Call this first to orient yourself.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "top_n": {"type": "integer", "default": 15}
                }
            }
        },
        {
            "name": "list_requests",
            "description": "List captured HTTP/HTTPS/WS/SSE requests from the active Tapline session (newest first). Supports both structured filters (app, host, method, status, errors_only) and Tapline query syntax.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Optional Tapline filter syntax e.g. 'status:5xx app:chrome host:api'"},
                    "app": {"type": "string", "description": "Filter by app/process name or LAN device e.g. 'chrome.exe' or 'LAN 192.168.1.125'"},
                    "host": {"type": "string", "description": "Filter by hostname substring e.g. 'api.example.com'"},
                    "method": {"type": "string", "description": "Filter by HTTP method e.g. 'GET', 'POST'"},
                    "status": {"type": "string", "description": "Filter by status code or class e.g. '500', '4xx', '5xx'"},
                    "errors_only": {"type": "boolean", "default": false, "description": "Only return failed or 4xx/5xx requests"},
                    "limit": {"type": "integer", "default": 30}
                }
            }
        },
        {
            "name": "get_request_detail",
            "description": "Get full headers, timing, failure info, rule hits, and decoded request/response bodies for a specific request ID (sensitive headers auto-redacted by default).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": "integer"},
                    "max_body_chars": {"type": "integer", "default": 16000}
                },
                "required": ["id"]
            }
        },
        {
            "name": "search_requests",
            "description": "Full-text or regex search across URLs, headers, and bodies in the active session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "regex": {"type": "boolean", "default": false},
                    "limit": {"type": "integer", "default": 25}
                },
                "required": ["query"]
            }
        },
        {
            "name": "get_sse_assembled",
            "description": "Get the assembled LLM/SSE stream (content, reasoning/thinking, tool calls, token counts, TTFT) for an SSE request ID.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": "integer"}
                },
                "required": ["id"]
            }
        },
        {
            "name": "get_ws_frames",
            "description": "Get captured WebSocket frames (direction, opcode, text or base64 payload, timestamp) for a WebSocket request ID.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": "integer"},
                    "offset": {"type": "integer", "default": 0},
                    "limit": {"type": "integer", "default": 50}
                },
                "required": ["id"]
            }
        },
        {
            "name": "diff_requests",
            "description": "Compare two captured requests (headers and decoded bodies) and return only the differing hunks.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "left_id": {"type": "integer"},
                    "right_id": {"type": "integer"},
                    "max_lines": {"type": "integer", "default": 120}
                },
                "required": ["left_id", "right_id"]
            }
        },
        {
            "name": "list_rules",
            "description": "List currently configured Tapline rules (SSL bypass, Map Local, Map Remote, Rewrite, Blocks, Breakpoints, Throttles, trusted self-signed hosts).",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "add_map_local_rule",
            "description": "Add a Map Local mock rule (requires MCP allow_write enabled in Tapline settings).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string"},
                    "url_pattern": {"type": "string"},
                    "local_path": {"type": "string"},
                    "status_code": {"type": "integer", "default": 200},
                    "method": {"type": "string"},
                    "content_type": {"type": "string"}
                },
                "required": ["name", "url_pattern", "local_path"]
            }
        },
        {
            "name": "add_rewrite_rule",
            "description": "Add a live Rewrite rule to mutate request/response headers, status code, body text, or a JSONPath field (requires MCP allow_write enabled).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string"},
                    "url_pattern": {"type": "string"},
                    "method": {"type": "string"},
                    "target": {"type": "string", "enum": ["request", "response"], "default": "response"},
                    "action": {
                        "type": "string",
                        "enum": ["set_json_path", "set_status", "set_header", "remove_header", "replace_body"]
                    },
                    "key": {"type": "string", "description": "JSONPath (e.g. $.code), header name, or search text for replace_body"},
                    "value": {"type": "string", "description": "JSON literal for set_json_path, header value, status code string, or replacement text"}
                },
                "required": ["name", "url_pattern", "action"]
            }
        },
        {
            "name": "remove_rule",
            "description": "Delete a Tapline rule by its ID across any rule list (requires MCP allow_write enabled).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": "string"}
                },
                "required": ["id"]
            }
        },
        {
            "name": "replay_request",
            "description": "Replay an existing captured request with optional method, URL, header, or body overrides and return the live response (requires MCP allow_write enabled).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": "integer", "description": "Source request ID to replay"},
                    "method": {"type": "string"},
                    "url": {"type": "string"},
                    "headers_override": {
                        "type": "object",
                        "description": "Map of header name -> value to add or replace"
                    },
                    "body": {"type": "string", "description": "Optional replacement UTF-8 request body"},
                    "max_body_chars": {"type": "integer", "default": 12000}
                },
                "required": ["id"]
            }
        },
        {
            "name": "clear_session",
            "description": "Clear all captured traffic in the active session for a clean reproduction run (requires MCP allow_write enabled).",
            "inputSchema": {"type": "object", "properties": {}}
        }
    ])
}

async fn execute_tool(
    state: Arc<ProxyRuntimeState>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let (auto_redact, allow_write) = {
        let cfg = state.config.read();
        (cfg.mcp.auto_redact, cfg.mcp.allow_write)
    };

    match name {
        "get_session_overview" => {
            let top_n = args.get("top_n").and_then(|v| v.as_u64()).unwrap_or(15) as usize;
            let stats = state.store.stats();
            let apps: Vec<Value> = state
                .store
                .summarize_processes()
                .into_iter()
                .take(top_n)
                .map(|a| json!({"name": a.name, "count": a.count, "errors": a.error_count}))
                .collect();
            let hosts: Vec<Value> = state
                .store
                .summarize_domains()
                .into_iter()
                .take(top_n)
                .map(|d| json!({"host": d.host, "count": d.count, "errors": d.error_count}))
                .collect();
            let recent_errors: Vec<Value> = state
                .store
                .snapshot_active_records()
                .into_iter()
                .rev()
                .filter(|r| r.is_error())
                .take(8)
                .map(|r| {
                    json!({
                        "id": r.id,
                        "method": r.request.method,
                        "url": r.request.url,
                        "status": r.status_code(),
                        "app": r.app_label(),
                        "failure": r.failure.as_ref().map(|f| f.message.clone()),
                    })
                })
                .collect();
            let (allow_lan, port) = {
                let cfg = state.config.read();
                (cfg.allow_lan, cfg.port)
            };
            Ok(json!({
                "proxy_port": port,
                "allow_lan": allow_lan,
                "approved_lan_ips": state.approved_lan_ips_list(),
                "pending_lan_ips": state.pending_lan_ips.read().clone(),
                "recording": state.is_recording(),
                "stats": {
                    "total_in_session": stats.total_in_session,
                    "error_count": stats.total_errors,
                    "active_connections": stats.active_connections,
                },
                "apps": apps,
                "hosts": hosts,
                "recent_errors": recent_errors,
            }))
        }
        "list_requests" => {
            let mut parts: Vec<String> = Vec::new();
            if let Some(q) = args.get("query").and_then(|v| v.as_str()) {
                if !q.trim().is_empty() {
                    parts.push(q.trim().to_string());
                }
            }
            if let Some(m) = args.get("method").and_then(|v| v.as_str()) {
                if !m.trim().is_empty() {
                    parts.push(format!("method:{}", m.trim()));
                }
            }
            if let Some(st) = args.get("status").and_then(|v| v.as_str()) {
                if !st.trim().is_empty() {
                    parts.push(format!("status:{}", st.trim()));
                }
            }
            let app_filter = args
                .get("app")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let host_filter = args
                .get("host")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let errors_only = args
                .get("errors_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(30) as usize;

            let q = FilterQuery::parse(&parts.join(" "));
            let qf = if errors_only {
                QuickFilter::Errors
            } else {
                QuickFilter::All
            };
            let recs = state.store.filtered_records(qf, &q, None, None);
            let slice: Vec<Value> = recs
                .iter()
                .rev()
                .filter(|r| {
                    if let Some(a) = app_filter {
                        if !r.app_label().to_ascii_lowercase().contains(&a.to_ascii_lowercase()) {
                            return false;
                        }
                    }
                    if let Some(h) = host_filter {
                        if !r
                            .request
                            .host
                            .to_ascii_lowercase()
                            .contains(&h.to_ascii_lowercase())
                        {
                            return false;
                        }
                    }
                    true
                })
                .take(limit)
                .map(|r| {
                    json!({
                        "id": r.id,
                        "method": r.request.method,
                        "url": r.request.url,
                        "status": r.status_code(),
                        "protocol": r.protocol.label(),
                        "type": r.display_type(),
                        "app": r.app_label(),
                        "duration_ms": r.timing.total_ms,
                        "size": r.total_response_bytes(),
                        "failure": r.failure.as_ref().map(|f| f.message.clone()),
                    })
                })
                .collect();
            Ok(json!({"count": slice.len(), "requests": slice}))
        }
        "get_request_detail" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing required parameter: id".to_string())?;
            let max_chars = args
                .get("max_body_chars")
                .and_then(|v| v.as_u64())
                .unwrap_or(16_000) as usize;
            let rec = state
                .store
                .get_record(id)
                .ok_or_else(|| format!("Request #{id} not found"))?;
            Ok(format_record_detail(&state, &rec, auto_redact, max_chars))
        }
        "search_requests" => {
            let query = args
                .get("query")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing query".to_string())?;
            let regex = args.get("regex").and_then(|v| v.as_bool()).unwrap_or(false);
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(25) as usize;
            let matches = state.store.global_search(&SearchOptions {
                query: query.to_string(),
                regex,
                case_sensitive: false,
                search_url: true,
                search_headers: true,
                search_body: true,
            });
            let items: Vec<Value> = matches
                .into_iter()
                .take(limit)
                .map(|m| json!({"record_id": m.record_id, "location": m.location, "snippet": m.snippet}))
                .collect();
            Ok(json!({"count": items.len(), "matches": items}))
        }
        "get_sse_assembled" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing id".to_string())?;
            let rec = state
                .store
                .get_record(id)
                .ok_or_else(|| format!("Request #{id} not found"))?;
            let assembled = assemble_llm_stream(&rec.sse_events);
            Ok(serde_json::to_value(assembled).unwrap_or(Value::Null))
        }
        "get_ws_frames" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing id".to_string())?;
            let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            let rec = state
                .store
                .get_record(id)
                .ok_or_else(|| format!("Request #{id} not found"))?;
            let total = rec.ws_frames.len();
            let frames: Vec<Value> = rec
                .ws_frames
                .iter()
                .skip(offset)
                .take(limit)
                .map(|f| {
                    let dir = match f.direction {
                        WsDirection::ClientToServer => "send",
                        WsDirection::ServerToClient => "recv",
                    };
                    json!({
                        "seq": f.seq,
                        "direction": dir,
                        "opcode": f.opcode.label(),
                        "fin": f.fin,
                        "size": f.payload_len,
                        "timestamp_ms": f.timestamp_ms,
                        "preview": truncate_chars(&f.preview, 4000),
                    })
                })
                .collect();
            Ok(json!({
                "record_id": id,
                "url": rec.request.url,
                "total_frames": total,
                "returned": frames.len(),
                "frames": frames,
            }))
        }
        "diff_requests" => {
            let left_id = args
                .get("left_id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing left_id".to_string())?;
            let right_id = args
                .get("right_id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing right_id".to_string())?;
            let max_lines = args.get("max_lines").and_then(|v| v.as_u64()).unwrap_or(120) as usize;
            let mut left = state
                .store
                .get_record(left_id)
                .ok_or_else(|| format!("Request #{left_id} not found"))?;
            let mut right = state
                .store
                .get_record(right_id)
                .ok_or_else(|| format!("Request #{right_id} not found"))?;
            if auto_redact {
                left.request.headers = redact_headers(&left.request.headers);
                right.request.headers = redact_headers(&right.request.headers);
                if let Some(r) = left.response.as_mut() {
                    r.headers = redact_headers(&r.headers);
                }
                if let Some(r) = right.response.as_mut() {
                    r.headers = redact_headers(&r.headers);
                }
            }
            let diff = diff_records(&left, &right, &state.store.bodies);
            Ok(json!({
                "left": {"id": diff.left_id, "title": diff.left_title},
                "right": {"id": diff.right_id, "title": diff.right_title},
                "redacted": auto_redact,
                "request_headers_diff": format_changed_diff(&diff.request_headers, max_lines),
                "request_body_diff": format_changed_diff(&diff.request_body, max_lines),
                "response_headers_diff": format_changed_diff(&diff.response_headers, max_lines),
                "response_body_diff": format_changed_diff(&diff.response_body, max_lines),
            }))
        }
        "list_rules" => {
            let cfg = state.config.read();
            Ok(json!({
                "rules": cfg.rules,
                "insecure_upstream_hosts": cfg.insecure_upstream_hosts,
            }))
        }
        "add_map_local_rule" => {
            require_write(allow_write)?;
            let rname = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or("Missing name")?;
            let pattern = args
                .get("url_pattern")
                .and_then(|v| v.as_str())
                .ok_or("Missing url_pattern")?;
            let local_path = args
                .get("local_path")
                .and_then(|v| v.as_str())
                .ok_or("Missing local_path")?;
            let status_code = args
                .get("status_code")
                .and_then(|v| v.as_u64())
                .unwrap_or(200) as u16;
            let method = args
                .get("method")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let content_type = args
                .get("content_type")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let rule = MapLocalRule {
                id: uuid::Uuid::new_v4().to_string(),
                name: rname.to_string(),
                enabled: true,
                url_pattern: pattern.to_string(),
                exclude_pattern: String::new(),
                method,
                local_path: local_path.into(),
                status_code,
                content_type,
                extra_headers: vec![],
            };
            let mut cfg = state.config.write();
            cfg.rules.map_local.push(rule.clone());
            let _ = cfg.save();
            Ok(json!({"added": rule}))
        }
        "add_rewrite_rule" => {
            require_write(allow_write)?;
            let rname = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or("Missing name")?;
            let pattern = args
                .get("url_pattern")
                .and_then(|v| v.as_str())
                .ok_or("Missing url_pattern")?;
            let method = args
                .get("method")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let target = match args
                .get("target")
                .and_then(|v| v.as_str())
                .unwrap_or("response")
            {
                "request" => RewriteTarget::Request,
                _ => RewriteTarget::Response,
            };
            let action_kind = args
                .get("action")
                .and_then(|v| v.as_str())
                .ok_or("Missing action")?;
            let key = args.get("key").and_then(|v| v.as_str()).unwrap_or("");
            let value = args.get("value").and_then(|v| v.as_str()).unwrap_or("");

            let action = match action_kind {
                "set_json_path" => {
                    if key.trim().is_empty() {
                        return Err("set_json_path requires 'key' (e.g. '$.code')".into());
                    }
                    RewriteAction::SetJsonPath {
                        path: key.to_string(),
                        json_value: value.to_string(),
                    }
                }
                "set_status" => {
                    let status: u16 = value
                        .trim()
                        .parse()
                        .map_err(|_| "set_status requires numeric 'value' (e.g. '500')".to_string())?;
                    RewriteAction::SetStatus { status }
                }
                "set_header" => {
                    if key.trim().is_empty() {
                        return Err("set_header requires 'key' (header name)".into());
                    }
                    RewriteAction::SetHeader {
                        name: key.to_string(),
                        value: value.to_string(),
                    }
                }
                "remove_header" => {
                    if key.trim().is_empty() {
                        return Err("remove_header requires 'key' (header name)".into());
                    }
                    RewriteAction::RemoveHeader {
                        name: key.to_string(),
                    }
                }
                "replace_body" => RewriteAction::ReplaceBodyRegex {
                    pattern: key.to_string(),
                    replacement: value.to_string(),
                },
                other => return Err(format!("Unsupported rewrite action: {other}")),
            };

            let rule = RewriteRule {
                id: uuid::Uuid::new_v4().to_string(),
                name: rname.to_string(),
                enabled: true,
                url_pattern: pattern.to_string(),
                exclude_pattern: String::new(),
                method,
                target,
                action,
            };
            let mut cfg = state.config.write();
            cfg.rules.rewrites.push(rule.clone());
            let _ = cfg.save();
            Ok(json!({"added": rule}))
        }
        "remove_rule" => {
            require_write(allow_write)?;
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("Missing id")?;
            let mut cfg = state.config.write();
            let before = cfg.rules.map_local.len()
                + cfg.rules.map_remote.len()
                + cfg.rules.rewrites.len()
                + cfg.rules.blocks.len()
                + cfg.rules.ssl_bypass.len()
                + cfg.rules.breakpoints.len()
                + cfg.rules.throttles.len();
            cfg.rules.map_local.retain(|r| r.id != id);
            cfg.rules.map_remote.retain(|r| r.id != id);
            cfg.rules.rewrites.retain(|r| r.id != id);
            cfg.rules.blocks.retain(|r| r.id != id);
            cfg.rules.ssl_bypass.retain(|r| r.id != id);
            cfg.rules.breakpoints.retain(|r| r.id != id);
            cfg.rules.throttles.retain(|r| r.id != id);
            let after = cfg.rules.map_local.len()
                + cfg.rules.map_remote.len()
                + cfg.rules.rewrites.len()
                + cfg.rules.blocks.len()
                + cfg.rules.ssl_bypass.len()
                + cfg.rules.breakpoints.len()
                + cfg.rules.throttles.len();
            let removed = before.saturating_sub(after);
            if removed > 0 {
                let _ = cfg.save();
            }
            Ok(json!({"removed": removed, "id": id}))
        }
        "replay_request" => {
            require_write(allow_write)?;
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or("Missing id")?;
            let max_chars = args
                .get("max_body_chars")
                .and_then(|v| v.as_u64())
                .unwrap_or(12_000) as usize;
            let src = state
                .store
                .get_record(id)
                .ok_or_else(|| format!("Request #{id} not found"))?;
            let method = args
                .get("method")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| src.request.method.clone());
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| src.request.url.clone());
            let mut headers = src.request.headers.clone();
            if let Some(overrides) = args.get("headers_override").and_then(|v| v.as_object()) {
                for (k, v) in overrides {
                    if let Some(vs) = v.as_str() {
                        headers.retain(|h| !h.name.eq_ignore_ascii_case(k));
                        headers.push(HeaderEntry {
                            name: k.clone(),
                            value: vs.to_string(),
                        });
                    }
                }
            }
            let body = if let Some(b) = args.get("body").and_then(|v| v.as_str()) {
                Bytes::from(b.as_bytes().to_vec())
            } else {
                state
                    .store
                    .bodies
                    .load(&src.request.body)
                    .unwrap_or_default()
            };

            let new_id = replay_once(
                state.clone(),
                ReplayRequest {
                    method,
                    url,
                    headers,
                    body,
                    source_record_id: Some(id),
                },
            )
            .await
            .map_err(|e| format!("Replay failed: {e}"))?;

            let replayed = state
                .store
                .get_record(new_id)
                .ok_or_else(|| format!("Replayed record #{new_id} unavailable"))?;
            Ok(format_record_detail(&state, &replayed, auto_redact, max_chars))
        }
        "clear_session" => {
            require_write(allow_write)?;
            state.store.clear_active_session();
            Ok(json!({"cleared": true}))
        }
        _ => Err(format!("Unknown tool: {name}")),
    }
}

fn require_write(allow_write: bool) -> Result<(), String> {
    if !allow_write {
        Err("MCP write access is disabled. Enable 'Allow Rule Writes' in Tapline Settings -> AI / MCP first.".into())
    } else {
        Ok(())
    }
}

fn format_record_detail(
    state: &ProxyRuntimeState,
    rec: &tapline_core::TrafficRecord,
    auto_redact: bool,
    max_chars: usize,
) -> Value {
    let req_headers = if auto_redact {
        redact_headers(&rec.request.headers)
    } else {
        rec.request.headers.clone()
    };
    let req_body_text = state
        .store
        .bodies
        .load(&rec.request.body)
        .ok()
        .and_then(|b| {
            let dec = decode_body(
                b,
                rec.request.content_type.as_deref(),
                rec.request.content_encoding.as_deref(),
            );
            dec.pretty_text.or(dec.text)
        })
        .map(|s| truncate_chars(&s, max_chars));

    let resp_val = rec.response.as_ref().map(|resp| {
        let rh = if auto_redact {
            redact_headers(&resp.headers)
        } else {
            resp.headers.clone()
        };
        let rb = state
            .store
            .bodies
            .load(&resp.body)
            .ok()
            .and_then(|b| {
                let dec = decode_body(
                    b,
                    resp.content_type.as_deref(),
                    resp.content_encoding.as_deref(),
                );
                dec.pretty_text.or(dec.text)
            })
            .map(|s| truncate_chars(&s, max_chars));
        json!({
            "status": resp.status,
            "reason": resp.reason,
            "headers": rh,
            "body": rb,
            "raw_size": resp.raw_size,
        })
    });

    json!({
        "id": rec.id,
        "redacted": auto_redact,
        "protocol": rec.protocol.label(),
        "app": rec.app_label(),
        "timing": rec.timing,
        "failure": rec.failure,
        "rule_hits": rec.rule_hits,
        "request": {
            "method": rec.request.method,
            "url": rec.request.url,
            "headers": req_headers,
            "body": req_body_text,
        },
        "response": resp_val,
        "sse_event_count": rec.sse_events.len(),
        "ws_frame_count": rec.ws_frames.len(),
    })
}

fn format_changed_diff(lines: &[DiffLine], max_lines: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        if line.tag == DiffTag::Equal {
            continue;
        }
        let prefix = match line.tag {
            DiffTag::Delete => "-",
            DiffTag::Insert => "+",
            DiffTag::Equal => " ",
        };
        out.push(format!("{prefix}{}", line.text));
        if out.len() >= max_lines {
            out.push("...[truncated]".into());
            break;
        }
    }
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push_str("\n...[truncated]");
        out
    }
}

fn json_resp(
    status: StatusCode,
    val: &Value,
    session_id: Option<&str>,
) -> Response<Full<Bytes>> {
    let mut builder = Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "application/json");
    if let Some(sid) = session_id {
        builder = builder.header("Mcp-Session-Id", sid);
    }
    builder
        .body(Full::new(Bytes::from(
            serde_json::to_vec(val).unwrap_or_default(),
        )))
        .unwrap()
}
