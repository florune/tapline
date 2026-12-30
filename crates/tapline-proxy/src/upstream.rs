use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use base64::Engine as _;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore, SignatureScheme};
use tapline_core::rules::wildcard_match;
use tapline_core::{UpstreamMode, UpstreamProxyConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
pub struct ConnectMeta {
    pub tcp_ms: f64,
    pub tls_ms: Option<f64>,
    pub via_upstream: bool,
    pub alpn_h2: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedUpstream {
    pub host: String,
    pub port: u16,
    pub is_socks5: bool,
    pub username: String,
    pub password: String,
}

/// Abstract upstream connector trait so we can swap `rustls` for BoringSSL/JA3
/// or add per-domain mTLS client certificates in the future without touching MITM code.
pub trait UpstreamConnector: Send + Sync {
    fn connect_tcp(
        &self,
        host: String,
        port: u16,
        upstream: Option<ResolvedUpstream>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(TcpStream, ConnectMeta)>> + Send + '_>>;

    fn connect_tls(
        &self,
        host: String,
        port: u16,
        upstream: Option<ResolvedUpstream>,
        allow_insecure: bool,
        alpn_h2: bool,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(TlsStream<TcpStream>, ConnectMeta)>> + Send + '_>,
    >;
}

pub struct RustlsUpstreamConnector {
    strict_h2: Arc<ClientConfig>,
    strict_h1: Arc<ClientConfig>,
    insecure_h2: Arc<ClientConfig>,
    insecure_h1: Arc<ClientConfig>,
}

impl RustlsUpstreamConnector {
    pub fn new() -> Result<Self> {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let roots = Arc::new(roots);
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());

        let build_strict = |alpn: Vec<Vec<u8>>| -> Result<Arc<ClientConfig>> {
            let mut cfg = ClientConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()?
                .with_root_certificates(roots.clone())
                .with_no_client_auth();
            cfg.alpn_protocols = alpn;
            Ok(Arc::new(cfg))
        };

        let build_insecure = |alpn: Vec<Vec<u8>>| -> Result<Arc<ClientConfig>> {
            let mut cfg = ClientConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(NoCertVerifier))
                .with_no_client_auth();
            cfg.alpn_protocols = alpn;
            Ok(Arc::new(cfg))
        };

        Ok(Self {
            strict_h2: build_strict(vec![b"h2".to_vec(), b"http/1.1".to_vec()])?,
            strict_h1: build_strict(vec![b"http/1.1".to_vec()])?,
            insecure_h2: build_insecure(vec![b"h2".to_vec(), b"http/1.1".to_vec()])?,
            insecure_h1: build_insecure(vec![b"http/1.1".to_vec()])?,
        })
    }
}

impl UpstreamConnector for RustlsUpstreamConnector {
    fn connect_tcp(
        &self,
        host: String,
        port: u16,
        upstream: Option<ResolvedUpstream>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(TcpStream, ConnectMeta)>> + Send + '_>>
    {
        Box::pin(async move { connect_tcp_inner(&host, port, upstream.as_ref()).await })
    }

    fn connect_tls(
        &self,
        host: String,
        port: u16,
        upstream: Option<ResolvedUpstream>,
        allow_insecure: bool,
        alpn_h2: bool,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(TlsStream<TcpStream>, ConnectMeta)>> + Send + '_>,
    > {
        let tls_cfg = match (allow_insecure, alpn_h2) {
            (false, true) => self.strict_h2.clone(),
            (false, false) => self.strict_h1.clone(),
            (true, true) => self.insecure_h2.clone(),
            (true, false) => self.insecure_h1.clone(),
        };
        Box::pin(async move {
            let (tcp, mut meta) = connect_tcp_inner(&host, port, upstream.as_ref()).await?;
            let tls_start = Instant::now();
            let server_name = ServerName::try_from(host.clone())
                .map_err(|_| anyhow!("Invalid TLS server name: {host}"))?;
            let connector = TlsConnector::from(tls_cfg);
            let tls_stream = tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(server_name, tcp))
                .await
                .map_err(|_| anyhow!("Upstream TLS handshake timed out"))??;
            meta.tls_ms = Some(tls_start.elapsed().as_secs_f64() * 1000.0);
            meta.alpn_h2 = tls_stream
                .get_ref()
                .1
                .alpn_protocol()
                .is_some_and(|p| p == b"h2");
            Ok((tls_stream, meta))
        })
    }
}

pub fn resolve_upstream_for_host(
    cfg: &UpstreamProxyConfig,
    detected: Option<&tapline_win::DetectedUpstream>,
    target_host: &str,
) -> Option<ResolvedUpstream> {
    if cfg
        .bypass_list
        .iter()
        .any(|pat| wildcard_match(pat, target_host))
    {
        return None;
    }
    match cfg.mode {
        UpstreamMode::Direct => None,
        UpstreamMode::AutoDetect => detected.map(|d| ResolvedUpstream {
            host: d.host.clone(),
            port: d.port,
            is_socks5: d.is_socks5,
            username: String::new(),
            password: String::new(),
        }),
        UpstreamMode::ManualHttp => {
            if cfg.host.trim().is_empty() || cfg.port == 0 {
                None
            } else {
                Some(ResolvedUpstream {
                    host: cfg.host.trim().to_string(),
                    port: cfg.port,
                    is_socks5: false,
                    username: cfg.username.clone(),
                    password: cfg.password.clone(),
                })
            }
        }
        UpstreamMode::ManualSocks5 => {
            if cfg.host.trim().is_empty() || cfg.port == 0 {
                None
            } else {
                Some(ResolvedUpstream {
                    host: cfg.host.trim().to_string(),
                    port: cfg.port,
                    is_socks5: true,
                    username: cfg.username.clone(),
                    password: cfg.password.clone(),
                })
            }
        }
    }
}

async fn connect_tcp_inner(
    host: &str,
    port: u16,
    upstream: Option<&ResolvedUpstream>,
) -> Result<(TcpStream, ConnectMeta)> {
    let start = Instant::now();
    let Some(up) = upstream else {
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port)))
            .await
            .map_err(|_| anyhow!("TCP connect to {host}:{port} timed out"))??;
        let _ = stream.set_nodelay(true);
        return Ok((
            stream,
            ConnectMeta {
                tcp_ms: start.elapsed().as_secs_f64() * 1000.0,
                tls_ms: None,
                via_upstream: false,
                alpn_h2: false,
            },
        ));
    };

    let mut stream =
        tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((up.host.as_str(), up.port)))
            .await
            .map_err(|_| anyhow!("Upstream proxy {}:{} timed out", up.host, up.port))??;
    let _ = stream.set_nodelay(true);

    if up.is_socks5 {
        socks5_handshake(&mut stream, host, port, &up.username, &up.password).await?;
    } else {
        http_connect_handshake(&mut stream, host, port, &up.username, &up.password).await?;
    }

    Ok((
        stream,
        ConnectMeta {
            tcp_ms: start.elapsed().as_secs_f64() * 1000.0,
            tls_ms: None,
            via_upstream: true,
            alpn_h2: false,
        },
    ))
}

async fn http_connect_handshake(
    stream: &mut TcpStream,
    target_host: &str,
    target_port: u16,
    username: &str,
    password: &str,
) -> Result<()> {
    let mut req = format!(
        "CONNECT {target_host}:{target_port} HTTP/1.1\r\nHost: {target_host}:{target_port}\r\n"
    );
    if !username.is_empty() {
        let cred =
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
        req.push_str(&format!("Proxy-Authorization: Basic {cred}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await?;

    let mut buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        let n = stream.read(&mut byte).await?;
        if n == 0 {
            return Err(anyhow!("Upstream proxy closed during CONNECT"));
        }
        buf.push(byte[0]);
        if buf.len() > 8192 {
            return Err(anyhow!("Upstream proxy CONNECT response too large"));
        }
    }
    let header_str = String::from_utf8_lossy(&buf);
    let status_line = header_str.lines().next().unwrap_or("");
    if !status_line.contains(" 200") {
        return Err(anyhow!("Upstream proxy rejected CONNECT: {status_line}"));
    }
    Ok(())
}

async fn socks5_handshake(
    stream: &mut TcpStream,
    target_host: &str,
    target_port: u16,
    username: &str,
    password: &str,
) -> Result<()> {
    let has_auth = !username.is_empty();
    if has_auth {
        stream.write_all(&[0x05, 0x02, 0x00, 0x02]).await?;
    } else {
        stream.write_all(&[0x05, 0x01, 0x00]).await?;
    }
    let mut method_resp = [0u8; 2];
    stream.read_exact(&mut method_resp).await?;
    if method_resp[0] != 0x05 {
        return Err(anyhow!("Invalid SOCKS5 response"));
    }
    if method_resp[1] == 0x02 {
        let u = username.as_bytes();
        let p = password.as_bytes();
        let mut auth = Vec::with_capacity(3 + u.len() + p.len());
        auth.push(0x01);
        auth.push(u.len() as u8);
        auth.extend_from_slice(u);
        auth.push(p.len() as u8);
        auth.extend_from_slice(p);
        stream.write_all(&auth).await?;
        let mut auth_resp = [0u8; 2];
        stream.read_exact(&mut auth_resp).await?;
        if auth_resp[1] != 0x00 {
            return Err(anyhow!("SOCKS5 authentication failed"));
        }
    } else if method_resp[1] != 0x00 {
        return Err(anyhow!("SOCKS5 proxy rejected auth methods"));
    }

    let host_bytes = target_host.as_bytes();
    let mut cmd = Vec::with_capacity(7 + host_bytes.len());
    cmd.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, host_bytes.len() as u8]);
    cmd.extend_from_slice(host_bytes);
    cmd.extend_from_slice(&target_port.to_be_bytes());
    stream.write_all(&cmd).await?;

    let mut head = [0u8; 4];
    stream.read_exact(&mut head).await?;
    if head[1] != 0x00 {
        return Err(anyhow!("SOCKS5 CONNECT failed with code {}", head[1]));
    }
    match head[3] {
        0x01 => {
            let mut skip = [0u8; 6];
            stream.read_exact(&mut skip).await?;
        }
        0x03 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await?;
            let mut skip = vec![0u8; len[0] as usize + 2];
            stream.read_exact(&mut skip).await?;
        }
        0x04 => {
            let mut skip = [0u8; 18];
            stream.read_exact(&mut skip).await?;
        }
        _ => return Err(anyhow!("SOCKS5 invalid address type")),
    }
    Ok(())
}

#[derive(Debug)]
struct NoCertVerifier;

impl ServerCertVerifier for NoCertVerifier {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        #[allow(deprecated)]
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}
