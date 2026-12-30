use std::net::SocketAddr;

use bytes::Bytes;
use http::{Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;

use crate::mitm::{ProxyBoxBody, ProxyRuntimeState};

const PORTAL_HOSTS: &[&str] = &[
    "tapline.cert",
    "tapline.ssl",
    "tapline.local",
    "ca.tapline",
    "tapline.ca",
];

/// Returns `true` when an incoming plain-HTTP request is targeting Tapline's built-in
/// mobile certificate download portal:
/// 1. Via proxy using short domain (`http://tapline.cert`, `http://tapline.ssl`, etc.)
/// 2. Directly visiting Tapline's listening socket (`http://<LAN-IP>:<port>/` or `/cert`
///    or `/tapline-ca.cer`), which works even BEFORE setting up the phone's Wi-Fi proxy!
pub fn is_portal_request(req: &Request<Incoming>, default_authority: Option<&str>) -> bool {
    if default_authority.is_some() {
        // Inside an HTTPS CONNECT tunnel — never hijack external HTTPS traffic
        return false;
    }

    // Direct browser visit to http://<LAN-IP>:<port>/... has no authority in the request-target
    if req.uri().authority().is_none() {
        return true;
    }

    if let Some(host) = req.uri().host() {
        let lower = host.to_ascii_lowercase();
        if PORTAL_HOSTS.contains(&lower.as_str()) {
            return true;
        }
    }
    false
}

pub fn serve_portal_request(
    state: &ProxyRuntimeState,
    req: &Request<Incoming>,
    peer_addr: SocketAddr,
) -> Response<ProxyBoxBody> {
    let path = req.uri().path().to_ascii_lowercase();

    match path.as_str() {
        "/tapline-ca.cer" | "/ca.cer" | "/ssl" | "/ios" => Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "application/x-x509-ca-cert")
            .header(
                "Content-Disposition",
                "attachment; filename=\"Tapline-Root-CA.cer\"",
            )
            .header("Cache-Control", "no-store")
            .body(full_box(Bytes::copy_from_slice(state.ca.cert_der())))
            .unwrap(),

        "/tapline-ca.crt" | "/ca.crt" | "/android" => Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "application/x-x509-ca-cert")
            .header(
                "Content-Disposition",
                "attachment; filename=\"Tapline-Root-CA.crt\"",
            )
            .header("Cache-Control", "no-store")
            .body(full_box(Bytes::from(state.ca.cert_pem().as_bytes().to_vec())))
            .unwrap(),

        "/tapline-ca.pem" | "/ca.pem" | "/pem" => Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "application/x-pem-file")
            .header(
                "Content-Disposition",
                "attachment; filename=\"Tapline-Root-CA.pem\"",
            )
            .header("Cache-Control", "no-store")
            .body(full_box(Bytes::from(state.ca.cert_pem().as_bytes().to_vec())))
            .unwrap(),

        _ => {
            let client_ip = peer_addr.ip().to_string();
            let port = state.config.read().port;
            let host_display = req
                .headers()
                .get(http::header::HOST)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("tapline.cert");
            let html = render_portal_html(host_display, port, &client_ip);
            Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "text/html; charset=utf-8")
                .header("Cache-Control", "no-store")
                .body(full_box(Bytes::from(html.into_bytes())))
                .unwrap()
        }
    }
}

pub fn render_lan_approval_pending_response(client_ip: &str) -> Response<ProxyBoxBody> {
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Tapline - 等待电脑端确认</title>
<style>
  body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; background: #14161a; color: #eef1f7; margin: 0; padding: 28px 18px; }}
  .card {{ max-width: 440px; margin: 36px auto; background: #1e2128; border: 1px solid #2e3440; border-radius: 14px; padding: 22px; }}
  h1 {{ font-size: 18px; margin: 0 0 10px; color: #4cc2ff; }}
  p {{ font-size: 14px; line-height: 1.65; color: #b9c0cf; margin: 8px 0; }}
  code {{ background: #292e39; padding: 2px 6px; border-radius: 5px; color: #eef1f7; }}
</style>
</head>
<body>
  <div class="card">
    <h1>Tapline · 等待电脑端放行此设备</h1>
    <p>检测到新的局域网设备 <code>{client_ip}</code> 正在尝试通过 Tapline 抓包。</p>
    <p>请在电脑端 Tapline 界面点击 <strong>「允许接入」</strong> 后，刷新此页面即可开始抓包。</p>
  </div>
</body>
</html>"#
    );
    Response::builder()
        .status(StatusCode::FORBIDDEN)
        .header("Content-Type", "text/html; charset=utf-8")
        .body(full_box(Bytes::from(html.into_bytes())))
        .unwrap()
}

fn render_portal_html(host_display: &str, port: u16, client_ip: &str) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1">
<title>Tapline 手机抓包证书安装</title>
<style>
  :root {{ color-scheme: dark light; }}
  * {{ box-sizing: border-box; }}
  body {{
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", Roboto, sans-serif;
    background: #13151a; color: #f0f2f7; margin: 0; padding: 20px 16px 40px;
  }}
  .wrap {{ max-width: 520px; margin: 0 auto; }}
  .hero {{
    text-align: center; padding: 18px 12px 14px;
  }}
  .badge {{
    display: inline-block; font-size: 12px; padding: 4px 10px; border-radius: 999px;
    background: rgba(76,194,255,0.14); color: #4cc2ff; border: 1px solid rgba(76,194,255,0.35);
    margin-bottom: 10px;
  }}
  h1 {{ font-size: 22px; margin: 0 0 6px; }}
  .sub {{ font-size: 13px; color: #9aa2b2; margin: 0; }}
  .card {{
    background: #1c1f26; border: 1px solid #2b303c; border-radius: 14px;
    padding: 16px; margin-top: 14px;
  }}
  .card h2 {{ font-size: 15px; margin: 0 0 10px; color: #ffffff; }}
  .btn {{
    display: block; width: 100%; text-align: center; text-decoration: none;
    padding: 13px 14px; border-radius: 10px; font-weight: 600; font-size: 15px;
    margin-top: 10px;
  }}
  .btn-primary {{ background: #2dd4bf; color: #05201e; }}
  .btn-secondary {{ background: #272c36; color: #eef1f7; border: 1px solid #394050; }}
  .btn-ghost {{ background: transparent; color: #9aa2b2; border: 1px solid #2f3542; font-size: 13px; padding: 9px; }}
  ol {{ margin: 0; padding-left: 20px; color: #c4cad8; font-size: 13.5px; line-height: 1.75; }}
  li {{ margin-bottom: 5px; }}
  .note {{
    margin-top: 10px; padding: 10px 12px; border-radius: 9px;
    background: rgba(244,180,70,0.11); border: 1px solid rgba(244,180,70,0.32);
    color: #f4c66a; font-size: 12.5px; line-height: 1.6;
  }}
  .meta {{
    margin-top: 14px; text-align: center; font-size: 12px; color: #757d8f;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  }}
</style>
</head>
<body>
<div class="wrap">
  <div class="hero">
    <div class="badge">Tapline Mobile Capture</div>
    <h1>安装 HTTPS 根证书</h1>
    <p class="sub">每台电脑独立生成 · 仅用于本机抓包调试</p>
  </div>

  <div class="card">
    <h2>第一步：下载根证书</h2>
    <a class="btn btn-primary" href="/tapline-ca.cer">下载 iOS / iPadOS 证书 (.cer)</a>
    <a class="btn btn-secondary" href="/tapline-ca.crt">下载 Android 证书 (.crt)</a>
    <a class="btn btn-ghost" href="/tapline-ca.pem">下载通用 PEM 格式 (.pem)</a>
  </div>

  <div class="card">
    <h2>iPhone / iPad 安装步骤（必须完成第 3 步）</h2>
    <ol>
      <li>使用 <strong>Safari</strong> 点击上方「下载 iOS 证书」，弹窗点<strong>允许</strong>。</li>
      <li>打开 <strong>设置 → 已下载描述文件</strong>（或 通用 → VPN 与设备管理），安装 <strong>Tapline Root CA</strong>。</li>
      <li><strong>关键一步</strong>：打开 <strong>设置 → 通用 → 关于本机 → 证书信任设置</strong>，打开 <strong>Tapline Root CA</strong> 的完全信任开关。</li>
      <li>确保手机 Wi-Fi 手动代理已指向本电脑（端口 <strong>{port}</strong>），并在电脑端 Tapline 点击「允许接入」。</li>
    </ol>
  </div>

  <div class="card">
    <h2>Android 安装步骤</h2>
    <ol>
      <li>点击上方「下载 Android 证书 (.crt)」保存到手机。</li>
      <li>打开手机 <strong>设置 → 安全 → 更多安全设置 → 加密与凭据 → 安装证书 → CA 证书</strong>，选择刚才下载的 <code>Tapline-Root-CA.crt</code>。</li>
      <li>在 Wi-Fi 设置中将代理改为手动，填写电脑局域网 IP 和端口 <strong>{port}</strong>，并在电脑端点击「允许接入」。</li>
    </ol>
    <div class="note">
      提示：Android 7+ 浏览器和自研 Debug 包可直接解密 HTTPS；部分第三方正式版 App 受系统限制默认不信任用户证书。
    </div>
  </div>

  <div class="meta">当前访问：{host_display} · 设备 IP：{client_ip}</div>
</div>
</body>
</html>"#
    )
}

fn full_box(bytes: Bytes) -> ProxyBoxBody {
    Full::new(bytes)
        .map_err(|never| match never {})
        .boxed()
}
