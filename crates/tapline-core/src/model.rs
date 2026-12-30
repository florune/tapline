use std::path::PathBuf;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub type RecordId = u64;
pub type SessionId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    Http1,
    Http2,
    WebSocket,
    Sse,
    Tunnel,
    Failed,
}

impl Protocol {
    pub fn label(self) -> &'static str {
        match self {
            Protocol::Http1 => "HTTP/1.1",
            Protocol::Http2 => "HTTP/2",
            Protocol::WebSocket => "WS",
            Protocol::Sse => "SSE",
            Protocol::Tunnel => "TUNNEL",
            Protocol::Failed => "FAILED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailureKind {
    TlsClientRejected,
    TlsUpstreamError,
    DnsError,
    ConnectTimeout,
    UpstreamRefused,
    ProxyError,
    Other,
}

impl FailureKind {
    pub fn label(self) -> &'static str {
        match self {
            FailureKind::TlsClientRejected => "TLS Client Rejected (Possible SSL Pinning)",
            FailureKind::TlsUpstreamError => "Upstream TLS Handshake / Cert Error",
            FailureKind::DnsError => "DNS Resolution Failed",
            FailureKind::ConnectTimeout => "Connection Timeout",
            FailureKind::UpstreamRefused => "Upstream Connection Refused",
            FailureKind::ProxyError => "Upstream Proxy Error",
            FailureKind::Other => "Connection Error",
        }
    }

    pub fn suggests_ssl_bypass(self) -> bool {
        matches!(
            self,
            FailureKind::TlsClientRejected | FailureKind::TlsUpstreamError
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailureInfo {
    pub kind: FailureKind,
    pub message: String,
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HeaderEntry {
    pub name: String,
    pub value: String,
}

impl HeaderEntry {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimingBreakdown {
    pub dns_ms: Option<f64>,
    pub tcp_ms: Option<f64>,
    pub tls_ms: Option<f64>,
    pub ttfb_ms: Option<f64>,
    pub total_ms: Option<f64>,
    pub via_upstream: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BodyRef {
    Empty,
    Inline(#[serde(with = "bytes_base64")] Bytes),
    Spilled {
        path: PathBuf,
        len: usize,
    },
}

impl Default for BodyRef {
    fn default() -> Self {
        Self::Empty
    }
}

impl BodyRef {
    pub fn len(&self) -> usize {
        match self {
            BodyRef::Empty => 0,
            BodyRef::Inline(b) => b.len(),
            BodyRef::Spilled { len, .. } => *len,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_spilled(&self) -> bool {
        matches!(self, BodyRef::Spilled { .. })
    }
}

mod bytes_base64 {
    use base64::Engine as _;
    use bytes::Bytes;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &Bytes, serializer: S) -> Result<S::Ok, S::Error> {
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        serializer.serialize_str(&encoded)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Bytes, D::Error> {
        let s = String::deserialize(deserializer)?;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(s)
            .map_err(serde::de::Error::custom)?;
        Ok(Bytes::from(decoded))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BodyKind {
    Empty,
    Json,
    Sse,
    Html,
    Xml,
    JavaScript,
    Css,
    FormUrlEncoded,
    Multipart,
    GraphQl,
    PlainText,
    Image,
    Binary,
}

impl BodyKind {
    pub fn label(self) -> &'static str {
        match self {
            BodyKind::Empty => "-",
            BodyKind::Json => "JSON",
            BodyKind::Sse => "SSE",
            BodyKind::Html => "HTML",
            BodyKind::Xml => "XML",
            BodyKind::JavaScript => "JS",
            BodyKind::Css => "CSS",
            BodyKind::FormUrlEncoded => "FORM",
            BodyKind::Multipart => "MULTIPART",
            BodyKind::GraphQl => "GQL",
            BodyKind::PlainText => "TEXT",
            BodyKind::Image => "IMAGE",
            BodyKind::Binary => "BIN",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestPart {
    pub method: String,
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
    pub url: String,
    pub http_version: String,
    pub headers: Vec<HeaderEntry>,
    pub body: BodyRef,
    pub content_type: Option<String>,
    pub content_encoding: Option<String>,
    pub raw_size: usize,
}

impl RequestPart {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }

    pub fn query_params(&self) -> Vec<(String, String)> {
        url::Url::parse(&self.url)
            .map(|u| {
                u.query_pairs()
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn cookies(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for h in &self.headers {
            if h.name.eq_ignore_ascii_case("cookie") {
                for part in h.value.split(';') {
                    let trimmed = part.trim();
                    if let Some((k, v)) = trimmed.split_once('=') {
                        out.push((k.trim().to_string(), v.trim().to_string()));
                    }
                }
            }
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResponsePart {
    pub status: u16,
    pub reason: String,
    pub http_version: String,
    pub headers: Vec<HeaderEntry>,
    pub body: BodyRef,
    pub content_type: Option<String>,
    pub content_encoding: Option<String>,
    pub raw_size: usize,
    pub body_kind: BodyKind,
}

impl ResponsePart {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }

    pub fn set_cookies(&self) -> Vec<String> {
        self.headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("set-cookie"))
            .map(|h| h.value.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SseEvent {
    pub seq: usize,
    pub timestamp_ms: u64,
    pub event: Option<String>,
    pub id: Option<String>,
    pub data: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WsDirection {
    ClientToServer,
    ServerToClient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WsOpcode {
    Continuation,
    Text,
    Binary,
    Close,
    Ping,
    Pong,
    Unknown(u8),
}

impl WsOpcode {
    pub fn from_u8(v: u8) -> Self {
        match v & 0x0f {
            0x0 => WsOpcode::Continuation,
            0x1 => WsOpcode::Text,
            0x2 => WsOpcode::Binary,
            0x8 => WsOpcode::Close,
            0x9 => WsOpcode::Ping,
            0xA => WsOpcode::Pong,
            other => WsOpcode::Unknown(other),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WsOpcode::Continuation => "CONT",
            WsOpcode::Text => "TEXT",
            WsOpcode::Binary => "BIN",
            WsOpcode::Close => "CLOSE",
            WsOpcode::Ping => "PING",
            WsOpcode::Pong => "PONG",
            WsOpcode::Unknown(_) => "OTHER",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsFrame {
    pub seq: usize,
    pub timestamp_ms: u64,
    pub direction: WsDirection,
    pub opcode: WsOpcode,
    pub fin: bool,
    pub payload_len: usize,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleHit {
    pub kind: String,
    pub rule_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RowColor {
    None,
    Red,
    Amber,
    Green,
    Blue,
    Purple,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordState {
    Pending,
    Streaming,
    Paused,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficRecord {
    pub id: RecordId,
    pub session_id: SessionId,
    pub started_at: DateTime<Utc>,
    pub protocol: Protocol,
    pub state: RecordState,
    pub process: Option<ProcessInfo>,
    pub client_addr: String,
    pub request: RequestPart,
    pub response: Option<ResponsePart>,
    pub timing: TimingBreakdown,
    pub failure: Option<FailureInfo>,
    pub sse_events: Vec<SseEvent>,
    pub ws_frames: Vec<WsFrame>,
    pub rule_hits: Vec<RuleHit>,
    pub starred: bool,
    pub note: String,
    pub color: RowColor,
    pub replayed_from: Option<RecordId>,
}

impl TrafficRecord {
    pub fn status_code(&self) -> Option<u16> {
        self.response.as_ref().map(|r| r.status)
    }

    pub fn display_type(&self) -> &'static str {
        if self.protocol == Protocol::WebSocket {
            return "WS";
        }
        if self.protocol == Protocol::Sse {
            return "SSE";
        }
        if self.protocol == Protocol::Tunnel {
            return "TUNNEL";
        }
        if self.failure.is_some() || self.protocol == Protocol::Failed {
            return "ERR";
        }
        self.response
            .as_ref()
            .map(|r| r.body_kind.label())
            .unwrap_or("...")
    }

    pub fn total_response_bytes(&self) -> usize {
        self.response.as_ref().map(|r| r.raw_size).unwrap_or(0)
    }

    pub fn is_error(&self) -> bool {
        self.failure.is_some()
            || self.state == RecordState::Failed
            || self.status_code().is_some_and(|s| s >= 400)
    }

    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.response
            .as_ref()
            .and_then(|r| r.header(name))
            .or_else(|| self.request.header(name))
    }

    pub fn app_label(&self) -> &str {
        self.process
            .as_ref()
            .map(|p| p.name.as_str())
            .unwrap_or("unknown")
    }
}
