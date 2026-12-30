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
use tapline_core::{
    FilterQuery, MapLocalRule, QuickFilter, SearchOptions, assemble_llm_stream,
};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::mitm::ProxyRuntimeState;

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
    if req.uri().path() == "/health" {
        return Ok(json_resp(
            StatusCode::OK,
            &json!({"status": "ok", "server": "tapline-mcp"}),
        ));
    }
    if req.method() != Method::POST {
        return Ok(json_resp(
            StatusCode::METHOD_NOT_ALLOWED,
            &json!({"error": "POST JSON-RPC 2.0 to /mcp"}),
        ));
    }

    let body = match req.into_body().collect().await {
        Ok(b) => b.to_bytes(),
        Err(_) => {
            return Ok(json_resp(
                StatusCode::BAD_REQUEST,
                &json!({"error": "Failed to read request body"}),
            ));
        }
    };
    let rpc: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return Ok(json_resp(
                StatusCode::BAD_REQUEST,
                &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}}),
            ));
        }
    };

    let id = rpc.get("id").cloned().unwrap_or(Value::Null);
    let method = rpc.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = rpc.get("params").cloned().unwrap_or(json!({}));

    let response = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-03-26",
                "serverInfo": {
                    "name": "tapline-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "capabilities": {
                    "tools": {}
                }
            }
        }),
        "notifications/initialized" => {
            return Ok(Response::builder()
                .status(StatusCode::ACCEPTED)
                .body(Full::new(Bytes::new()))
                .unwrap());
        }
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "list_requests",
                        "description": "List captured HTTP/HTTPS requests from the active Tapline session with optional structured filters.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "query": {"type": "string", "description": "Filter syntax e.g. 'status:5xx app:chrome host:api'"},
                                "limit": {"type": "integer", "default": 30}
                            }
                        }
                    },
                    {
                        "name": "get_request_detail",
                        "description": "Get full headers, timing, failure info, and decoded request/response bodies for a specific request ID (sensitive headers auto-redacted by default).",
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
                        "description": "Get the assembled LLM/SSE stream (content, reasoning, tool calls, token counts, TTFB) for an SSE request ID.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "id": {"type": "integer"}
                            },
                            "required": ["id"]
                        }
                    },
                    {
                        "name": "list_rules",
                        "description": "List currently configured Tapline rules (SSL bypass, Map Local, Map Remote, Rewrite, Breakpoints).",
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
                                "status_code": {"type": "integer", "default": 200}
                            },
                            "required": ["name", "url_pattern", "local_path"]
                        }
                    }
                ]
            }
        }),
        "tools/call" => {
            let tool_name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match execute_tool(&state, tool_name, &args) {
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

    Ok(json_resp(StatusCode::OK, &response))
}

fn execute_tool(state: &ProxyRuntimeState, name: &str, args: &Value) -> Result<Value, String> {
    let (auto_redact, allow_write) = {
        let cfg = state.config.read();
        (cfg.mcp.auto_redact, cfg.mcp.allow_write)
    };

    match name {
        "list_requests" => {
            let query_str = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(30) as usize;
            let q = FilterQuery::parse(query_str);
            let recs = state.store.filtered_records(QuickFilter::All, &q, None, None);
            let slice: Vec<Value> = recs
                .iter()
                .rev()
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

            Ok(json!({
                "id": rec.id,
                "redacted": auto_redact,
                "protocol": rec.protocol.label(),
                "app": rec.app_label(),
                "timing": rec.timing,
                "failure": rec.failure,
                "request": {
                    "method": rec.request.method,
                    "url": rec.request.url,
                    "headers": req_headers,
                    "body": req_body_text,
                },
                "response": resp_val,
                "sse_event_count": rec.sse_events.len(),
                "ws_frame_count": rec.ws_frames.len(),
            }))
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
        "list_rules" => {
            let rules = state.config.read().rules.clone();
            Ok(serde_json::to_value(rules).unwrap_or(Value::Null))
        }
        "add_map_local_rule" => {
            if !allow_write {
                return Err("MCP write access is disabled. Enable 'Allow MCP Write' in Tapline Settings first.".into());
            }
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
            let rule = MapLocalRule {
                id: uuid::Uuid::new_v4().to_string(),
                name: rname.to_string(),
                enabled: true,
                url_pattern: pattern.to_string(),
                exclude_pattern: String::new(),
                method: None,
                local_path: local_path.into(),
                status_code,
                content_type: None,
                extra_headers: vec![],
            };
            let mut cfg = state.config.write();
            cfg.rules.map_local.push(rule.clone());
            let _ = cfg.save();
            Ok(json!({"added": rule}))
        }
        _ => Err(format!("Unknown tool: {name}")),
    }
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

fn json_resp(status: StatusCode, val: &Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(
            serde_json::to_vec(val).unwrap_or_default(),
        )))
        .unwrap()
}
