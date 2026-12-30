use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{Request, Response, StatusCode};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use serde_json::json;
use tapline_core::*;
use tapline_proxy::{
    BreakpointDecision, CertAuthority, McpServerHandle, ProxyController, ProxyRuntimeState,
    ReplayRequest, replay_once,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsConnector;

async fn start_mock_upstream() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let io = TokioIo::new(stream);
                let svc = service_fn(|req: Request<Incoming>| async move {
                    let path = req.uri().path().to_string();
                    let resp = match path.as_str() {
                        "/api/hello" => Response::builder()
                            .status(StatusCode::OK)
                            .header("Content-Type", "application/json")
                            .header("Alt-Svc", r#"h3=":443"; ma=86400"#)
                            .body(Full::new(Bytes::from(r#"{"tier":"free","ok":true}"#)))
                            .unwrap(),
                        "/api/sse" => {
                            let sse_payload = concat!(
                                "data: {\"model\":\"gpt-4.1\",\"choices\":[{\"delta\":{\"content\":\"Hi \"}}]}\n\n",
                                "data: {\"model\":\"gpt-4.1\",\"choices\":[{\"delta\":{\"content\":\"from SSE\"},\"finish_reason\":\"stop\"}]}\n\n",
                                "data: [DONE]\n\n"
                            );
                            Response::builder()
                                .status(StatusCode::OK)
                                .header("Content-Type", "text/event-stream")
                                .body(Full::new(Bytes::from(sse_payload)))
                                .unwrap()
                        }
                        _ => Response::builder()
                            .status(StatusCode::NOT_FOUND)
                            .body(Full::new(Bytes::from("not found")))
                            .unwrap(),
                    };
                    Ok::<_, hyper::Error>(resp)
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, svc)
                    .await;
            });
        }
    });

    addr
}

async fn start_mock_ws_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut req_buf = vec![0u8; 2048];
            let _ = stream.read(&mut req_buf).await;
            let resp = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: dummy\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes()).await;

            // Read one masked text frame from client and echo back an unmasked text frame
            let mut frame = vec![0u8; 256];
            if let Ok(n) = stream.read(&mut frame).await
                && n >= 6
            {
                let len = (frame[1] & 0x7f) as usize;
                let mask = &frame[2..6];
                let mut payload = frame[6..6 + len].to_vec();
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= mask[i % 4];
                }
                let mut reply = vec![0x81, payload.len() as u8];
                reply.extend_from_slice(&payload);
                let _ = stream.write_all(&reply).await;
            }
        }
    });

    addr
}

async fn start_mock_tls_upstream(ca: &CertAuthority) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_cfg = ca.server_config_for_host("localhost").unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(server_cfg);

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acc = acceptor.clone();
            tokio::spawn(async move {
                if let Ok(tls) = acc.accept(stream).await {
                    let io = TokioIo::new(tls);
                    let svc = service_fn(|_req: Request<Incoming>| async move {
                        Ok::<_, hyper::Error>(
                            Response::builder()
                                .status(StatusCode::OK)
                                .header("Content-Type", "application/json")
                                .header("Alt-Svc", r#"h3=":443""#)
                                .body(Full::new(Bytes::from(r#"{"https_mitm":"ok"}"#)))
                                .unwrap(),
                        )
                    });
                    let _ = hyper_util::server::conn::auto::Builder::new(
                        hyper_util::rt::TokioExecutor::new(),
                    )
                    .serve_connection(io, svc)
                    .await;
                }
            });
        }
    });

    addr
}

async fn send_via_http_proxy(proxy_addr: SocketAddr, raw_req: &str) -> String {
    let mut stream = TcpStream::connect(proxy_addr).await.unwrap();
    stream.write_all(raw_req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut buf)).await;
    String::from_utf8_lossy(&buf).into_owned()
}

#[tokio::test]
async fn end_to_end_proxy_alt_svc_rewrite_sse_breakpoint_and_mcp() {
    let upstream_addr = start_mock_upstream().await;
    let temp_dir = std::env::temp_dir().join(format!("tapline-it-{}", uuid::Uuid::new_v4()));
    let bodies = Arc::new(BodyStore::new(temp_dir.join("spill"), 1024).unwrap());
    let store = Arc::new(TrafficStore::new(bodies, 500));
    let ca = Arc::new(CertAuthority::load_or_create_in(&temp_dir.join("ca")).unwrap());

    let mut cfg = AppConfig::default();
    cfg.upstream.mode = UpstreamMode::Direct;
    cfg.strip_alt_svc = true;
    cfg.insecure_upstream_hosts.push("localhost".into());
    cfg.rules.rewrites.push(RewriteRule {
        id: "rw-1".into(),
        name: "Upgrade Tier".into(),
        enabled: true,
        url_pattern: "*/api/hello".into(),
        exclude_pattern: String::new(),
        method: None,
        target: RewriteTarget::Response,
        action: RewriteAction::SetJsonPath {
            path: "$.tier".into(),
            json_value: r#""pro""#.into(),
        },
    });
    let mock_file = temp_dir.join("mock.json");
    std::fs::write(&mock_file, r#"{"mocked":123}"#).unwrap();
    cfg.rules.map_local.push(MapLocalRule {
        id: "ml-1".into(),
        name: "Mock Endpoint".into(),
        enabled: true,
        url_pattern: "*/api/mocked".into(),
        exclude_pattern: String::new(),
        method: None,
        local_path: mock_file,
        status_code: 201,
        content_type: Some("application/json".into()),
        extra_headers: vec![],
    });
    cfg.rules.map_remote.push(MapRemoteRule {
        id: "mr-1".into(),
        name: "Prod to Local".into(),
        enabled: true,
        url_pattern: "http://prod.tapline.local/*".into(),
        exclude_pattern: String::new(),
        method: None,
        target_scheme: "http".into(),
        target_host: "127.0.0.1".into(),
        target_port: upstream_addr.port(),
        target_path_prefix: None,
        preserve_host_header: false,
    });

    let state = ProxyRuntimeState::new(cfg, store.clone(), ca.clone()).unwrap();
    let proxy = ProxyController::start(state.clone(), "127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();

    // 1. Plain HTTP + Alt-Svc stripping + JSONPath rewrite
    let raw_req = format!(
        "GET http://{upstream_addr}/api/hello HTTP/1.1\r\nHost: {upstream_addr}\r\nAuthorization: Bearer supersecret999\r\nConnection: close\r\n\r\n"
    );
    let raw_resp = send_via_http_proxy(proxy.listen_addr, &raw_req).await;
    assert!(raw_resp.contains("200 OK"), "resp was: {raw_resp}");
    assert!(!raw_resp.to_ascii_lowercase().contains("alt-svc"));
    assert!(raw_resp.contains(r#""tier":"pro""#));

    // 2. Map Local
    let mock_req = format!(
        "GET http://{upstream_addr}/api/mocked HTTP/1.1\r\nHost: {upstream_addr}\r\nConnection: close\r\n\r\n"
    );
    let mock_resp = send_via_http_proxy(proxy.listen_addr, &mock_req).await;
    assert!(mock_resp.contains("201 Created"));
    assert!(mock_resp.contains(r#"{"mocked":123}"#));

    // 3. Map Remote (prod.tapline.local -> local upstream_addr)
    let mr_req = "GET http://prod.tapline.local/api/hello HTTP/1.1\r\nHost: prod.tapline.local\r\nConnection: close\r\n\r\n";
    let mr_resp = send_via_http_proxy(proxy.listen_addr, mr_req).await;
    assert!(mr_resp.contains("200 OK"), "map remote resp: {mr_resp}");
    assert!(mr_resp.contains(r#""tier":"pro""#));

    // 4. SSE streaming + LLM chunk assembly
    let sse_req = format!(
        "GET http://{upstream_addr}/api/sse HTTP/1.1\r\nHost: {upstream_addr}\r\nConnection: close\r\n\r\n"
    );
    let sse_resp = send_via_http_proxy(proxy.listen_addr, &sse_req).await;
    assert!(sse_resp.contains("text/event-stream"));
    tokio::time::sleep(Duration::from_millis(80)).await;
    let sse_rec = store
        .snapshot_active_records()
        .into_iter()
        .find(|r| r.request.path_and_query == "/api/sse")
        .expect("SSE captured");
    assert_eq!(assemble_llm_stream(&sse_rec.sse_events).content, "Hi from SSE");

    // 5. HTTPS MITM end-to-end (client trusts Tapline CA -> decrypted request captured)
    let tls_upstream = start_mock_tls_upstream(&ca).await;
    {
        let mut tcp = TcpStream::connect(proxy.listen_addr).await.unwrap();
        let connect_req = format!(
            "CONNECT localhost:{} HTTP/1.1\r\nHost: localhost:{}\r\n\r\n",
            tls_upstream.port(),
            tls_upstream.port()
        );
        tcp.write_all(connect_req.as_bytes()).await.unwrap();
        let mut head = vec![0u8; 256];
        let n = tcp.read(&mut head).await.unwrap();
        assert!(String::from_utf8_lossy(&head[..n]).contains("200"));

        let mut roots = RootCertStore::empty();
        roots
            .add(CertificateDer::from(ca.cert_der().to_vec()))
            .unwrap();
        #[allow(deprecated)]
        let client_cfg = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
        let connector = TlsConnector::from(Arc::new(client_cfg));
        let mut tls = connector
            .connect(ServerName::try_from("localhost").unwrap(), tcp)
            .await
            .unwrap();
        tls.write_all(b"GET /secret HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut out = Vec::new();
        let _ = tls.read_to_end(&mut out).await;
        let out_str = String::from_utf8_lossy(&out);
        assert!(out_str.contains(r#"{"https_mitm":"ok"}"#), "HTTPS MITM got: {out_str}");
        assert!(!out_str.to_ascii_lowercase().contains("alt-svc"));
    }

    // 6. TLS Client Rejection (Authentic SSL Pinning simulation: real TLS ClientHello with untrusted CA!)
    {
        let mut tcp = TcpStream::connect(proxy.listen_addr).await.unwrap();
        tcp.write_all(b"CONNECT pinned.example.com:443 HTTP/1.1\r\nHost: pinned.example.com:443\r\n\r\n")
            .await
            .unwrap();
        let mut head = vec![0u8; 128];
        let _ = tcp.read(&mut head).await;
        // Real TLS client with an empty RootCertStore rejects Tapline's leaf cert (true SSL Pinning)
        let untrusted_cfg = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(RootCertStore::empty())
        .with_no_client_auth();
        let untrusted_conn = TlsConnector::from(Arc::new(untrusted_cfg));
        let server_name = ServerName::try_from("pinned.example.com").unwrap();
        let res = untrusted_conn.connect(server_name, tcp).await;
        assert!(res.is_err(), "untrusted TLS client must reject Tapline leaf cert");
        tokio::time::sleep(Duration::from_millis(80)).await;
        let fail_rec = store
            .snapshot_active_records()
            .into_iter()
            .find(|r| r.request.host == "pinned.example.com")
            .expect("TLS failure must be visibly captured");
        assert_eq!(fail_rec.protocol, Protocol::Failed);
        assert_eq!(
            fail_rec.failure.as_ref().unwrap().kind,
            FailureKind::TlsClientRejected
        );
    }

    // 7. WebSocket upgrade lossless relay + live RFC6455 frame tap
    let ws_addr = start_mock_ws_server().await;
    {
        let mut tcp = TcpStream::connect(proxy.listen_addr).await.unwrap();
        let ws_req = format!(
            "GET http://{ws_addr}/ws HTTP/1.1\r\nHost: {ws_addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        tcp.write_all(ws_req.as_bytes()).await.unwrap();
        let mut resp_buf = vec![0u8; 512];
        let n = tcp.read(&mut resp_buf).await.unwrap();
        assert!(String::from_utf8_lossy(&resp_buf[..n]).contains("101"));

        // Send masked text frame "hello-ws"
        let msg = b"hello-ws";
        let mask = [0x12, 0x34, 0x56, 0x78];
        let mut frame = vec![0x81, 0x80 | (msg.len() as u8)];
        frame.extend_from_slice(&mask);
        for (i, &b) in msg.iter().enumerate() {
            frame.push(b ^ mask[i % 4]);
        }
        tcp.write_all(&frame).await.unwrap();
        let mut echo = vec![0u8; 64];
        let en = tokio::time::timeout(Duration::from_secs(2), tcp.read(&mut echo))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&echo[2..en], b"hello-ws");
        drop(tcp);
        tokio::time::sleep(Duration::from_millis(80)).await;
        let ws_rec = store
            .snapshot_active_records()
            .into_iter()
            .find(|r| r.protocol == Protocol::WebSocket)
            .expect("WS captured");
        assert!(ws_rec.ws_frames.iter().any(|f| f.preview == "hello-ws"));
    }

    // 8. Breakpoint pause & live edit
    state.config.write().rules.breakpoints.push(BreakpointRule {
        id: "bp-1".into(),
        name: "Pause Hello".into(),
        enabled: true,
        url_pattern: "*/api/hello".into(),
        exclude_pattern: String::new(),
        method: Some("GET".into()),
        phase: BreakpointPhase::Response,
    });
    let proxy_addr = proxy.listen_addr;
    let bp_task = tokio::spawn(async move { send_via_http_proxy(proxy_addr, &raw_req).await });
    tokio::time::sleep(Duration::from_millis(120)).await;
    let pending = state.breakpoints.list_pending();
    assert_eq!(pending.len(), 1);
    state.breakpoints.resolve(
        pending[0].id,
        BreakpointDecision::ResumeModified {
            status: Some(202),
            headers: vec![HeaderEntry::new("Content-Type", "application/json")],
            body: br#"{"edited":"yes"}"#.to_vec(),
        },
    );
    let bp_resp = bp_task.await.unwrap();
    assert!(bp_resp.contains("202 Accepted"));
    assert!(bp_resp.contains(r#"{"edited":"yes"}"#));

    // 9. Replay request
    let replayed_id = replay_once(
        state.clone(),
        ReplayRequest {
            method: "GET".into(),
            url: format!("http://{upstream_addr}/api/hello"),
            headers: vec![],
            body: Bytes::new(),
            source_record_id: Some(1),
        },
    )
    .await
    .unwrap();
    let replayed = store.get_record(replayed_id).unwrap();
    assert_eq!(replayed.status_code(), Some(200));
    assert_eq!(replayed.replayed_from, Some(1));

    // 10. Local MCP Server: redacted get_request_detail + write guard
    let mcp = McpServerHandle::start(state.clone(), 0).await.unwrap();
    let mcp_call = |payload: serde_json::Value| {
        let addr = mcp.listen_addr;
        async move {
            let body = serde_json::to_string(&payload).unwrap();
            let req = format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let raw = send_via_http_proxy(addr, &req).await;
            let (_, json_part) = raw.split_once("\r\n\r\n").unwrap();
            serde_json::from_str::<serde_json::Value>(json_part).unwrap()
        }
    };

    let detail = mcp_call(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "get_request_detail",
            "arguments": { "id": 1 }
        }
    }))
    .await;
    let text = detail["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("[REDACTED]"));
    assert!(!text.contains("supersecret999"));

    let blocked_write = mcp_call(json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "add_map_local_rule",
            "arguments": { "name": "x", "url_pattern": "*", "local_path": "a.json" }
        }
    }))
    .await;
    assert_eq!(blocked_write["result"]["isError"], json!(true));

    // 10b. MCP protocol compliance (initialize + ping + tools/list + new analysis & write tools)
    let init_res = mcp_call(json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "initialize",
        "params": { "protocolVersion": "2025-03-26" }
    }))
    .await;
    assert_eq!(init_res["result"]["protocolVersion"], json!("2025-03-26"));

    let ping_res = mcp_call(json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "ping"
    }))
    .await;
    assert_eq!(ping_res["result"], json!({}));

    let tools_list = mcp_call(json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/list"
    }))
    .await;
    assert_eq!(tools_list["result"]["tools"].as_array().unwrap().len(), 13);

    let overview = mcp_call(json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "tools/call",
        "params": { "name": "get_session_overview", "arguments": {} }
    }))
    .await;
    let ov_text = overview["result"]["content"][0]["text"].as_str().unwrap();
    assert!(ov_text.contains("total_in_session"));

    let diff_res = mcp_call(json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": { "name": "diff_requests", "arguments": { "left_id": 1, "right_id": 2 } }
    }))
    .await;
    assert!(diff_res["result"]["isError"].is_null());

    // Enable write access temporarily to test add_rewrite_rule -> remove_rule -> replay_request
    state.config.write().mcp.allow_write = true;
    let add_rw = mcp_call(json!({
        "jsonrpc": "2.0",
        "id": 8,
        "method": "tools/call",
        "params": {
            "name": "add_rewrite_rule",
            "arguments": {
                "name": "MCP Status Rewrite",
                "url_pattern": "*/api/test-rw",
                "target": "response",
                "action": "set_status",
                "value": "201"
            }
        }
    }))
    .await;
    let add_rw_json: serde_json::Value =
        serde_json::from_str(add_rw["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let added_rule_id = add_rw_json["added"]["id"].as_str().unwrap().to_string();
    let rm_rw = mcp_call(json!({
        "jsonrpc": "2.0",
        "id": 9,
        "method": "tools/call",
        "params": { "name": "remove_rule", "arguments": { "id": added_rule_id } }
    }))
    .await;
    let rm_rw_json: serde_json::Value =
        serde_json::from_str(rm_rw["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(rm_rw_json["removed"], json!(1));
    state.config.write().mcp.allow_write = false;

    // 11. Built-in Mobile Certificate Download Portal (direct /cert + http://tapline.cert)
    let portal_html = send_via_http_proxy(
        proxy.listen_addr,
        &format!(
            "GET /cert HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            proxy.listen_addr
        ),
    )
    .await;
    assert!(portal_html.starts_with("HTTP/1.1 200"));
    assert!(portal_html.contains("/tapline-ca.cer"));
    assert!(portal_html.contains("/tapline-ca.crt"));

    let crt_resp = send_via_http_proxy(
        proxy.listen_addr,
        "GET http://tapline.cert/tapline-ca.crt HTTP/1.1\r\nHost: tapline.cert\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(crt_resp.starts_with("HTTP/1.1 200"));
    assert!(crt_resp.contains("BEGIN CERTIFICATE"));

    // 12. Non-TLS protocol inside CONNECT tunnel (e.g., Telegram MTProto / raw TCP on port 443)
    //     must be automatically sniffed and transparently passed through without InvalidContentType!
    let raw_echo_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raw_echo_addr = raw_echo_listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = raw_echo_listener.accept().await {
            let mut buf = [0u8; 64];
            if let Ok(n) = s.read(&mut buf).await {
                let _ = s.write_all(&buf[..n]).await;
            }
        }
    });
    let mut non_tls_conn = TcpStream::connect(proxy.listen_addr).await.unwrap();
    let connect_req = format!(
        "CONNECT 127.0.0.1:{} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
        raw_echo_addr.port(),
        raw_echo_addr.port()
    );
    non_tls_conn.write_all(connect_req.as_bytes()).await.unwrap();
    let mut connect_resp = [0u8; 128];
    let n = non_tls_conn.read(&mut connect_resp).await.unwrap();
    assert!(String::from_utf8_lossy(&connect_resp[..n]).contains("200"));
    // Send arbitrary non-TLS binary bytes (first byte 0xef != 0x16, like Telegram MTProto)
    let payload = [0xefu8, 0x01, 0x02, 0x03, 0x42, 0x99];
    non_tls_conn.write_all(&payload).await.unwrap();
    let mut echoed = [0u8; 6];
    tokio::time::timeout(Duration::from_secs(3), non_tls_conn.read_exact(&mut echoed))
        .await
        .expect("non-TLS CONNECT tunnel timed out")
        .expect("non-TLS CONNECT tunnel closed unexpectedly");
    assert_eq!(echoed, payload);

    // 13. LAN device discovery via cert portal helper
    let lan_peer: SocketAddr = "192.168.1.125:54321".parse().unwrap();
    state.note_lan_device_seen(lan_peer);
    assert!(state.pending_lan_ips.read().contains(&"192.168.1.125".to_string()));

    mcp.stop();
    proxy.stop();
    let _ = std::fs::remove_dir_all(&temp_dir);
}
