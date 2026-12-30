use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;
use bytes::Bytes;

use crate::model::{BodyKind, BodyRef, HeaderEntry};

pub const DEFAULT_SPILL_THRESHOLD: usize = 256 * 1024;
const MAX_DECOMPRESSED_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug)]
pub struct BodyStore {
    spill_dir: PathBuf,
    spill_threshold: usize,
    seq: AtomicU64,
    spilled_bytes: AtomicU64,
}

impl BodyStore {
    pub fn new(spill_dir: PathBuf, spill_threshold: usize) -> Result<Self> {
        fs::create_dir_all(&spill_dir)?;
        Ok(Self {
            spill_dir,
            spill_threshold,
            seq: AtomicU64::new(1),
            spilled_bytes: AtomicU64::new(0),
        })
    }

    pub fn temp_default() -> Result<Self> {
        let dir = std::env::temp_dir()
            .join("tapline-spill")
            .join(format!("pid-{}", std::process::id()));
        Self::new(dir, DEFAULT_SPILL_THRESHOLD)
    }

    pub fn store(&self, data: Bytes) -> BodyRef {
        if data.is_empty() {
            return BodyRef::Empty;
        }
        if data.len() <= self.spill_threshold {
            return BodyRef::Inline(data);
        }
        let id = self.seq.fetch_add(1, Ordering::Relaxed);
        let path = self.spill_dir.join(format!("body-{id}.bin"));
        if fs::write(&path, &data).is_ok() {
            self.spilled_bytes
                .fetch_add(data.len() as u64, Ordering::Relaxed);
            BodyRef::Spilled {
                path,
                len: data.len(),
            }
        } else {
            BodyRef::Inline(data)
        }
    }

    pub fn load(&self, body: &BodyRef) -> Result<Bytes> {
        match body {
            BodyRef::Empty => Ok(Bytes::new()),
            BodyRef::Inline(b) => Ok(b.clone()),
            BodyRef::Spilled { path, .. } => {
                let raw = fs::read(path)?;
                Ok(Bytes::from(raw))
            }
        }
    }

    pub fn release(&self, body: &BodyRef) {
        if let BodyRef::Spilled { path, len } = body {
            let _ = fs::remove_file(path);
            let _ = self.spilled_bytes.fetch_update(
                Ordering::Relaxed,
                Ordering::Relaxed,
                |cur| Some(cur.saturating_sub(*len as u64)),
            );
        }
    }

    pub fn spilled_bytes(&self) -> u64 {
        self.spilled_bytes.load(Ordering::Relaxed)
    }

    pub fn spill_dir(&self) -> &Path {
        &self.spill_dir
    }
}

impl Drop for BodyStore {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.spill_dir);
    }
}

#[derive(Debug, Clone)]
pub struct DecodedBody {
    pub raw_bytes: Bytes,
    pub decoded_bytes: Bytes,
    pub was_decompressed: bool,
    pub encoding: Option<String>,
    pub text: Option<String>,
    pub pretty_text: Option<String>,
    pub kind: BodyKind,
}

pub fn decode_body(
    raw: Bytes,
    content_type: Option<&str>,
    content_encoding: Option<&str>,
) -> DecodedBody {
    if raw.is_empty() {
        return DecodedBody {
            raw_bytes: raw.clone(),
            decoded_bytes: raw,
            was_decompressed: false,
            encoding: content_encoding.map(str::to_string),
            text: None,
            pretty_text: None,
            kind: BodyKind::Empty,
        };
    }

    let (decoded_bytes, was_decompressed) = match decompress_if_needed(&raw, content_encoding) {
        Ok((bytes, did)) => (bytes, did),
        Err(_) => (raw.clone(), false),
    };

    let kind = detect_body_kind(content_type, &decoded_bytes);
    let text = match kind {
        BodyKind::Image | BodyKind::Binary | BodyKind::Empty => None,
        _ => match std::str::from_utf8(&decoded_bytes) {
            Ok(s) => Some(s.to_string()),
            Err(_) => {
                if decoded_bytes.iter().take(512).all(|&b| {
                    b == b'\n' || b == b'\r' || b == b'\t' || (0x20..=0x7e).contains(&b) || b >= 0x80
                }) {
                    Some(String::from_utf8_lossy(&decoded_bytes).into_owned())
                } else {
                    None
                }
            }
        },
    };

    let pretty_text = match (kind, &text) {
        (BodyKind::Json | BodyKind::GraphQl, Some(t)) => {
            serde_json::from_str::<serde_json::Value>(t)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok())
        }
        _ => None,
    };

    DecodedBody {
        raw_bytes: raw,
        decoded_bytes,
        was_decompressed,
        encoding: content_encoding.map(str::to_string),
        text,
        pretty_text,
        kind,
    }
}

pub fn decompress_if_needed(
    raw: &[u8],
    content_encoding: Option<&str>,
) -> Result<(Bytes, bool)> {
    let Some(enc) = content_encoding else {
        return Ok((Bytes::copy_from_slice(raw), false));
    };
    let enc_lower = enc.trim().to_ascii_lowercase();
    if enc_lower.is_empty() || enc_lower == "identity" {
        return Ok((Bytes::copy_from_slice(raw), false));
    }

    // Handle chained encodings right-to-left (e.g., "gzip, br")
    let mut current = raw.to_vec();
    let mut did = false;
    for part in enc_lower.split(',').rev().map(str::trim) {
        match part {
            "" | "identity" => {}
            "gzip" | "x-gzip" => {
                let mut decoder = flate2::read::GzDecoder::new(current.as_slice());
                current = read_bounded(&mut decoder, MAX_DECOMPRESSED_BYTES)?;
                did = true;
            }
            "deflate" => {
                let mut z = flate2::read::ZlibDecoder::new(current.as_slice());
                let res = read_bounded(&mut z, MAX_DECOMPRESSED_BYTES);
                current = match res {
                    Ok(v) => v,
                    Err(_) => {
                        let mut raw_d = flate2::read::DeflateDecoder::new(current.as_slice());
                        read_bounded(&mut raw_d, MAX_DECOMPRESSED_BYTES)?
                    }
                };
                did = true;
            }
            "br" => {
                let mut decoder = brotli::Decompressor::new(current.as_slice(), 4096);
                current = read_bounded(&mut decoder, MAX_DECOMPRESSED_BYTES)?;
                did = true;
            }
            "zstd" | "x-zstd" => {
                let mut decoder = ruzstd::decoding::StreamingDecoder::new(current.as_slice())
                    .map_err(|e| anyhow::anyhow!("zstd init error: {e}"))?;
                current = read_bounded(&mut decoder, MAX_DECOMPRESSED_BYTES)?;
                did = true;
            }
            _ => return Ok((Bytes::copy_from_slice(raw), false)),
        }
    }
    Ok((Bytes::from(current), did))
}

fn read_bounded<R: Read>(reader: &mut R, max_bytes: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut limited = reader.take((max_bytes + 1) as u64);
    limited.read_to_end(&mut out)?;
    if out.len() > max_bytes {
        out.truncate(max_bytes);
    }
    Ok(out)
}

pub fn detect_body_kind(content_type: Option<&str>, bytes: &[u8]) -> BodyKind {
    if bytes.is_empty() {
        return BodyKind::Empty;
    }
    if let Some(ct) = content_type {
        let mime = ct
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if mime == "text/event-stream" {
            return BodyKind::Sse;
        }
        if mime == "application/graphql" || mime.ends_with("+graphql") {
            return BodyKind::GraphQl;
        }
        if mime == "application/json" || mime.ends_with("+json") || mime == "text/json" {
            return BodyKind::Json;
        }
        if mime == "text/html" || mime == "application/xhtml+xml" {
            return BodyKind::Html;
        }
        if mime == "application/xml" || mime == "text/xml" || mime.ends_with("+xml") {
            return BodyKind::Xml;
        }
        if mime.contains("javascript") || mime == "application/ecmascript" {
            return BodyKind::JavaScript;
        }
        if mime == "text/css" {
            return BodyKind::Css;
        }
        if mime == "application/x-www-form-urlencoded" {
            return BodyKind::FormUrlEncoded;
        }
        if mime.starts_with("multipart/") {
            return BodyKind::Multipart;
        }
        if mime.starts_with("image/") {
            return BodyKind::Image;
        }
        if mime.starts_with("text/") {
            return sniff_text_kind(bytes);
        }
        if mime.starts_with("audio/")
            || mime.starts_with("video/")
            || mime.starts_with("font/")
            || mime == "application/octet-stream"
            || mime == "application/pdf"
            || mime == "application/zip"
            || mime == "application/wasm"
        {
            return BodyKind::Binary;
        }
    }
    // Fallback content sniffing
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF8")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
    {
        return BodyKind::Image;
    }
    if std::str::from_utf8(bytes).is_ok() {
        return sniff_text_kind(bytes);
    }
    BodyKind::Binary
}

fn sniff_text_kind(bytes: &[u8]) -> BodyKind {
    let trimmed = bytes
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .copied()
        .take(64)
        .collect::<Vec<_>>();
    if trimmed.first().is_some_and(|&c| c == b'{' || c == b'[')
        && serde_json::from_slice::<serde_json::Value>(bytes).is_ok()
    {
        return BodyKind::Json;
    }
    if trimmed.starts_with(b"<!DOCTYPE html")
        || trimmed.starts_with(b"<!doctype html")
        || trimmed.starts_with(b"<html")
    {
        return BodyKind::Html;
    }
    if trimmed.starts_with(b"<?xml") {
        return BodyKind::Xml;
    }
    BodyKind::PlainText
}

const SENSITIVE_HEADER_NAMES: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "api-key",
    "x-auth-token",
    "x-access-token",
    "x-csrf-token",
    "x-xsrf-token",
    "x-session-token",
    "anthropic-api-key",
    "x-goog-api-key",
];

pub fn is_sensitive_header(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SENSITIVE_HEADER_NAMES.iter().any(|&s| lower == s)
        || lower.contains("secret")
        || lower.contains("token")
        || lower.contains("apikey")
        || lower.contains("api-key")
}

pub fn redact_headers(headers: &[HeaderEntry]) -> Vec<HeaderEntry> {
    headers
        .iter()
        .map(|h| {
            if is_sensitive_header(&h.name) {
                HeaderEntry::new(&h.name, redact_secret_value(&h.value))
            } else {
                h.clone()
            }
        })
        .collect()
}

pub fn redact_secret_value(val: &str) -> String {
    if let Some((scheme, rest)) = val.split_once(' ')
        && (scheme.eq_ignore_ascii_case("bearer") || scheme.eq_ignore_ascii_case("basic"))
    {
        let preview = rest.chars().take(4).collect::<String>();
        return format!("{scheme} {preview}***[REDACTED]");
    }
    let preview = val.chars().take(4).collect::<String>();
    format!("{preview}***[REDACTED]")
}

pub fn format_bytes(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.2} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;

    #[test]
    fn gzip_decompression_and_json_pretty() {
        let raw_json = br#"{"hello":"world","n":42}"#;
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw_json).unwrap();
        let gz = enc.finish().unwrap();

        let decoded = decode_body(Bytes::from(gz), Some("application/json"), Some("gzip"));
        assert!(decoded.was_decompressed);
        assert_eq!(decoded.kind, BodyKind::Json);
        assert_eq!(decoded.text.as_deref(), Some(r#"{"hello":"world","n":42}"#));
        assert!(decoded.pretty_text.as_deref().unwrap().contains('\n'));
    }

    #[test]
    fn spill_to_disk_and_release() {
        let dir = std::env::temp_dir().join(format!("tapline-test-spill-{}", uuid::Uuid::new_v4()));
        let store = BodyStore::new(dir.clone(), 16).unwrap();
        let small = store.store(Bytes::from_static(b"tiny"));
        assert!(!small.is_spilled());
        let big = store.store(Bytes::from(vec![b'a'; 64]));
        assert!(big.is_spilled());
        assert_eq!(store.spilled_bytes(), 64);
        assert_eq!(store.load(&big).unwrap().len(), 64);
        store.release(&big);
        assert_eq!(store.spilled_bytes(), 0);
        drop(store);
        assert!(!dir.exists());
    }

    #[test]
    fn redacts_auth_headers() {
        let headers = vec![
            HeaderEntry::new("Authorization", "Bearer sk-1234567890"),
            HeaderEntry::new("Content-Type", "application/json"),
            HeaderEntry::new("X-API-Key", "secret-abcdef"),
        ];
        let redacted = redact_headers(&headers);
        assert!(redacted[0].value.contains("[REDACTED]"));
        assert!(!redacted[0].value.contains("567890"));
        assert_eq!(redacted[1].value, "application/json");
        assert!(redacted[2].value.contains("[REDACTED]"));
    }
}
