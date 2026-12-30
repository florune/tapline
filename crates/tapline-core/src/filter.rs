use regex::Regex;

use crate::body::{BodyStore, decode_body};
use crate::model::{BodyKind, Protocol, RecordId, TrafficRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickFilter {
    #[default]
    All,
    Json,
    Sse,
    WebSocket,
    Html,
    Errors,
    Slow,
    Starred,
}

impl QuickFilter {
    pub const ALL: [QuickFilter; 8] = [
        QuickFilter::All,
        QuickFilter::Json,
        QuickFilter::Sse,
        QuickFilter::WebSocket,
        QuickFilter::Html,
        QuickFilter::Errors,
        QuickFilter::Slow,
        QuickFilter::Starred,
    ];

    pub fn label(self) -> &'static str {
        match self {
            QuickFilter::All => "All",
            QuickFilter::Json => "JSON",
            QuickFilter::Sse => "SSE / AI",
            QuickFilter::WebSocket => "WS",
            QuickFilter::Html => "HTML",
            QuickFilter::Errors => "Errors",
            QuickFilter::Slow => "Slow (>1s)",
            QuickFilter::Starred => "Starred",
        }
    }

    pub fn matches(self, rec: &TrafficRecord) -> bool {
        match self {
            QuickFilter::All => true,
            QuickFilter::Json => rec
                .response
                .as_ref()
                .is_some_and(|r| r.body_kind == BodyKind::Json || r.body_kind == BodyKind::GraphQl),
            QuickFilter::Sse => {
                rec.protocol == Protocol::Sse
                    || rec
                        .response
                        .as_ref()
                        .is_some_and(|r| r.body_kind == BodyKind::Sse)
            }
            QuickFilter::WebSocket => rec.protocol == Protocol::WebSocket,
            QuickFilter::Html => rec
                .response
                .as_ref()
                .is_some_and(|r| r.body_kind == BodyKind::Html),
            QuickFilter::Errors => rec.is_error(),
            QuickFilter::Slow => rec.timing.total_ms.is_some_and(|ms| ms >= 1000.0),
            QuickFilter::Starred => rec.starred,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FilterQuery {
    pub raw: String,
    pub tokens: Vec<FilterToken>,
}

#[derive(Debug, Clone)]
pub enum FilterToken {
    Status { negated: bool, patterns: Vec<String> },
    Method { negated: bool, values: Vec<String> },
    Host { negated: bool, needle: String },
    App { negated: bool, needle: String },
    Type { negated: bool, values: Vec<String> },
    Ext { negated: bool, values: Vec<String> },
    MinDurationMs { negated: bool, ms: f64 },
    MaxDurationMs { negated: bool, ms: f64 },
    Body { negated: bool, needle: String },
    Header { negated: bool, needle: String },
    FreeText { negated: bool, needle: String },
}

impl FilterQuery {
    pub fn parse(raw: &str) -> Self {
        let mut tokens = Vec::new();
        for part in split_query_parts(raw) {
            let (negated, body) = if let Some(rest) = part.strip_prefix('!') {
                (true, rest)
            } else if let Some(rest) = part.strip_prefix('-') {
                (true, rest)
            } else {
                (false, part.as_str())
            };
            if body.is_empty() {
                continue;
            }
            if let Some((key, val)) = body.split_once(':') {
                let k = key.to_ascii_lowercase();
                let v = val.trim_matches('"').to_string();
                match k.as_str() {
                    "status" | "s" => {
                        let patterns = v
                            .split(',')
                            .map(|p| p.trim().to_ascii_lowercase())
                            .filter(|p| !p.is_empty())
                            .collect();
                        tokens.push(FilterToken::Status { negated, patterns });
                    }
                    "method" | "m" => {
                        let values = v
                            .split(',')
                            .map(|p| p.trim().to_ascii_uppercase())
                            .filter(|p| !p.is_empty())
                            .collect();
                        tokens.push(FilterToken::Method { negated, values });
                    }
                    "host" | "domain" | "h" => {
                        tokens.push(FilterToken::Host {
                            negated,
                            needle: v.to_ascii_lowercase(),
                        });
                    }
                    "app" | "proc" | "process" => {
                        tokens.push(FilterToken::App {
                            negated,
                            needle: v.to_ascii_lowercase(),
                        });
                    }
                    "type" | "t" => {
                        let values = v
                            .split(',')
                            .map(|p| p.trim().to_ascii_lowercase())
                            .filter(|p| !p.is_empty())
                            .collect();
                        tokens.push(FilterToken::Type { negated, values });
                    }
                    "ext" => {
                        let values = v
                            .split(',')
                            .map(|p| p.trim().trim_start_matches('.').to_ascii_lowercase())
                            .filter(|p| !p.is_empty())
                            .collect();
                        tokens.push(FilterToken::Ext { negated, values });
                    }
                    "duration" | "time" | "dur" => {
                        if let Some(rest) = v.strip_prefix('>')
                            && let Some(ms) = parse_duration_ms(rest)
                        {
                            tokens.push(FilterToken::MinDurationMs { negated, ms });
                        } else if let Some(rest) = v.strip_prefix('<')
                            && let Some(ms) = parse_duration_ms(rest)
                        {
                            tokens.push(FilterToken::MaxDurationMs { negated, ms });
                        } else if let Some(ms) = parse_duration_ms(&v) {
                            tokens.push(FilterToken::MinDurationMs { negated, ms });
                        }
                    }
                    "body" | "b" => {
                        tokens.push(FilterToken::Body {
                            negated,
                            needle: v.to_ascii_lowercase(),
                        });
                    }
                    "header" => {
                        tokens.push(FilterToken::Header {
                            negated,
                            needle: v.to_ascii_lowercase(),
                        });
                    }
                    _ => {
                        tokens.push(FilterToken::FreeText {
                            negated,
                            needle: body.to_ascii_lowercase(),
                        });
                    }
                }
            } else {
                tokens.push(FilterToken::FreeText {
                    negated,
                    needle: body.trim_matches('"').to_ascii_lowercase(),
                });
            }
        }
        Self {
            raw: raw.to_string(),
            tokens,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    pub fn matches(&self, rec: &TrafficRecord, bodies: Option<&BodyStore>) -> bool {
        for tok in &self.tokens {
            let (negated, matched) = match tok {
                FilterToken::Status { negated, patterns } => {
                    let hit = patterns.iter().any(|p| match_status(rec, p));
                    (*negated, hit)
                }
                FilterToken::Method { negated, values } => {
                    let hit = values
                        .iter()
                        .any(|m| rec.request.method.eq_ignore_ascii_case(m));
                    (*negated, hit)
                }
                FilterToken::Host { negated, needle } => {
                    let hit = rec.request.host.to_ascii_lowercase().contains(needle);
                    (*negated, hit)
                }
                FilterToken::App { negated, needle } => {
                    let hit = rec.app_label().to_ascii_lowercase().contains(needle);
                    (*negated, hit)
                }
                FilterToken::Type { negated, values } => {
                    let kind_label = rec.display_type().to_ascii_lowercase();
                    let ct = rec
                        .response
                        .as_ref()
                        .and_then(|r| r.content_type.as_deref())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let hit = values.iter().any(|v| {
                        kind_label == *v
                            || ct.contains(v)
                            || (v == "error" && rec.is_error())
                            || (v == "ws" && rec.protocol == Protocol::WebSocket)
                            || (v == "sse" && rec.protocol == Protocol::Sse)
                    });
                    (*negated, hit)
                }
                FilterToken::Ext { negated, values } => {
                    let path_only = rec
                        .request
                        .path_and_query
                        .split('?')
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let hit = values
                        .iter()
                        .any(|ext| path_only.ends_with(&format!(".{ext}")));
                    (*negated, hit)
                }
                FilterToken::MinDurationMs { negated, ms } => {
                    (*negated, rec.timing.total_ms.is_some_and(|t| t >= *ms))
                }
                FilterToken::MaxDurationMs { negated, ms } => {
                    (*negated, rec.timing.total_ms.is_some_and(|t| t <= *ms))
                }
                FilterToken::Header { negated, needle } => {
                    let hit = rec.request.headers.iter().any(|h| {
                        format!("{}: {}", h.name, h.value)
                            .to_ascii_lowercase()
                            .contains(needle)
                    }) || rec.response.as_ref().is_some_and(|r| {
                        r.headers.iter().any(|h| {
                            format!("{}: {}", h.name, h.value)
                                .to_ascii_lowercase()
                                .contains(needle)
                        })
                    });
                    (*negated, hit)
                }
                FilterToken::Body { negated, needle } => {
                    let hit = match bodies {
                        Some(bs) => record_body_contains(rec, bs, needle),
                        None => false,
                    };
                    (*negated, hit)
                }
                FilterToken::FreeText { negated, needle } => {
                    let status_match = rec
                        .status_code()
                        .is_some_and(|c| c.to_string().contains(needle));
                    let ct_match = rec
                        .response
                        .as_ref()
                        .and_then(|r| r.content_type.as_deref())
                        .is_some_and(|ct| ct.to_ascii_lowercase().contains(needle));
                    let hit = rec.request.url.to_ascii_lowercase().contains(needle)
                        || rec.request.method.to_ascii_lowercase().contains(needle)
                        || status_match
                        || rec.display_type().to_ascii_lowercase().contains(needle)
                        || ct_match
                        || rec.app_label().to_ascii_lowercase().contains(needle)
                        || rec.note.to_ascii_lowercase().contains(needle)
                        || rec
                            .failure
                            .as_ref()
                            .is_some_and(|f| f.message.to_ascii_lowercase().contains(needle));
                    (*negated, hit)
                }
            };
            if negated {
                if matched {
                    return false;
                }
            } else if !matched {
                return false;
            }
        }
        true
    }
}

fn record_body_contains(rec: &TrafficRecord, bodies: &BodyStore, needle_lower: &str) -> bool {
    if let Ok(req_bytes) = bodies.load(&rec.request.body) {
        let dec = decode_body(
            req_bytes,
            rec.request.content_type.as_deref(),
            rec.request.content_encoding.as_deref(),
        );
        if dec
            .text
            .as_deref()
            .is_some_and(|t| t.to_ascii_lowercase().contains(needle_lower))
        {
            return true;
        }
    }
    if let Some(resp) = &rec.response
        && let Ok(resp_bytes) = bodies.load(&resp.body)
    {
        let dec = decode_body(
            resp_bytes,
            resp.content_type.as_deref(),
            resp.content_encoding.as_deref(),
        );
        if dec
            .text
            .as_deref()
            .is_some_and(|t| t.to_ascii_lowercase().contains(needle_lower))
        {
            return true;
        }
    }
    rec.sse_events
        .iter()
        .any(|e| e.data.to_ascii_lowercase().contains(needle_lower))
}

fn match_status(rec: &TrafficRecord, pat: &str) -> bool {
    if pat == "err" || pat == "error" || pat == "fail" || pat == "failed" {
        return rec.is_error();
    }
    let Some(code) = rec.status_code() else {
        return false;
    };
    if let Some(digit) = pat.strip_suffix("xx")
        && let Ok(d) = digit.parse::<u16>()
    {
        return code / 100 == d;
    }
    if let Ok(exact) = pat.parse::<u16>() {
        return code == exact;
    }
    false
}

fn parse_duration_ms(s: &str) -> Option<f64> {
    let lower = s.trim().to_ascii_lowercase();
    if let Some(num) = lower.strip_suffix("ms") {
        num.trim().parse::<f64>().ok()
    } else if let Some(num) = lower.strip_suffix('s') {
        num.trim().parse::<f64>().ok().map(|v| v * 1000.0)
    } else {
        lower.parse::<f64>().ok()
    }
}

fn split_query_parts(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(ch);
            }
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

#[derive(Debug, Clone, Default)]
pub struct SearchOptions {
    pub query: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub search_url: bool,
    pub search_headers: bool,
    pub search_body: bool,
}

#[derive(Debug, Clone)]
pub struct SearchMatch {
    pub record_id: RecordId,
    pub location: String,
    pub snippet: String,
}

pub fn search_records(
    records: &[TrafficRecord],
    bodies: &BodyStore,
    opts: &SearchOptions,
) -> Vec<SearchMatch> {
    if opts.query.trim().is_empty() {
        return Vec::new();
    }
    let compiled_re = if opts.regex {
        let pat = if opts.case_sensitive {
            opts.query.clone()
        } else {
            format!("(?i){}", opts.query)
        };
        Regex::new(&pat).ok()
    } else {
        None
    };
    let needle_lower = opts.query.to_ascii_lowercase();

    let find_snippet = |haystack: &str| -> Option<String> {
        if let Some(re) = &compiled_re {
            let m = re.find(haystack)?;
            Some(extract_snippet(haystack, m.start(), m.end()))
        } else if opts.case_sensitive {
            let idx = haystack.find(&opts.query)?;
            Some(extract_snippet(haystack, idx, idx + opts.query.len()))
        } else {
            let lower = haystack.to_ascii_lowercase();
            let idx = lower.find(&needle_lower)?;
            Some(extract_snippet(&lower, idx, idx + needle_lower.len()))
        }
    };

    let mut matches = Vec::new();
    for rec in records {
        if opts.search_url
            && let Some(snippet) = find_snippet(&rec.request.url)
        {
            matches.push(SearchMatch {
                record_id: rec.id,
                location: "URL".to_string(),
                snippet,
            });
            continue;
        }
        if opts.search_headers {
            let mut found = None;
            for h in &rec.request.headers {
                let line = format!("{}: {}", h.name, h.value);
                if let Some(s) = find_snippet(&line) {
                    found = Some(("Req Header", s));
                    break;
                }
            }
            if found.is_none()
                && let Some(resp) = &rec.response
            {
                for h in &resp.headers {
                    let line = format!("{}: {}", h.name, h.value);
                    if let Some(s) = find_snippet(&line) {
                        found = Some(("Resp Header", s));
                        break;
                    }
                }
            }
            if let Some((loc, snippet)) = found {
                matches.push(SearchMatch {
                    record_id: rec.id,
                    location: loc.to_string(),
                    snippet,
                });
                continue;
            }
        }
        if opts.search_body {
            if let Ok(req_bytes) = bodies.load(&rec.request.body) {
                let dec = decode_body(
                    req_bytes,
                    rec.request.content_type.as_deref(),
                    rec.request.content_encoding.as_deref(),
                );
                if let Some(text) = &dec.text
                    && let Some(snippet) = find_snippet(text)
                {
                    matches.push(SearchMatch {
                        record_id: rec.id,
                        location: "Req Body".to_string(),
                        snippet,
                    });
                    continue;
                }
            }
            if let Some(resp) = &rec.response
                && let Ok(resp_bytes) = bodies.load(&resp.body)
            {
                let dec = decode_body(
                    resp_bytes,
                    resp.content_type.as_deref(),
                    resp.content_encoding.as_deref(),
                );
                if let Some(text) = &dec.text
                    && let Some(snippet) = find_snippet(text)
                {
                    matches.push(SearchMatch {
                        record_id: rec.id,
                        location: "Resp Body".to_string(),
                        snippet,
                    });
                    continue;
                }
            }
            if let Some(ev) = rec.sse_events.iter().find(|e| find_snippet(&e.data).is_some()) {
                matches.push(SearchMatch {
                    record_id: rec.id,
                    location: format!("SSE #{}", ev.seq),
                    snippet: find_snippet(&ev.data).unwrap_or_default(),
                });
            }
        }
    }
    matches
}

fn extract_snippet(s: &str, start: usize, end: usize) -> String {
    let mut s_idx = start.saturating_sub(28);
    while s_idx > 0 && !s.is_char_boundary(s_idx) {
        s_idx -= 1;
    }
    let mut e_idx = (end + 48).min(s.len());
    while e_idx < s.len() && !s.is_char_boundary(e_idx) {
        e_idx += 1;
    }
    s[s_idx..e_idx].replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use chrono::Utc;

    fn sample_record() -> TrafficRecord {
        TrafficRecord {
            id: 1,
            session_id: 1,
            started_at: Utc::now(),
            protocol: Protocol::Http2,
            state: RecordState::Completed,
            process: Some(ProcessInfo {
                pid: 123,
                name: "chrome.exe".into(),
                path: None,
            }),
            client_addr: "127.0.0.1:50000".into(),
            request: RequestPart {
                method: "POST".into(),
                scheme: "https".into(),
                host: "api.example.com".into(),
                port: 443,
                path_and_query: "/v1/chat/completions".into(),
                url: "https://api.example.com/v1/chat/completions".into(),
                http_version: "HTTP/2".into(),
                headers: vec![HeaderEntry::new("X-Trace-Id", "abc-999")],
                body: BodyRef::Empty,
                content_type: Some("application/json".into()),
                content_encoding: None,
                raw_size: 0,
            },
            response: Some(ResponsePart {
                status: 502,
                reason: "Bad Gateway".into(),
                http_version: "HTTP/2".into(),
                headers: vec![],
                body: BodyRef::Empty,
                content_type: Some("application/json".into()),
                content_encoding: None,
                raw_size: 128,
                body_kind: BodyKind::Json,
            }),
            timing: TimingBreakdown {
                total_ms: Some(1250.0),
                ..Default::default()
            },
            failure: None,
            sse_events: vec![],
            ws_frames: vec![],
            rule_hits: vec![],
            starred: false,
            note: String::new(),
            color: RowColor::None,
            replayed_from: None,
        }
    }

    #[test]
    fn structured_filter_works() {
        let rec = sample_record();
        let q = FilterQuery::parse("status:5xx method:POST app:chrome duration:>1s !ext:png");
        assert!(q.matches(&rec, None));

        let q2 = FilterQuery::parse("status:2xx");
        assert!(!q2.matches(&rec, None));

        // Plain keywords should match method, status, content type, host, and app effortlessly
        assert!(FilterQuery::parse("post").matches(&rec, None));
        assert!(FilterQuery::parse("502").matches(&rec, None));
        assert!(FilterQuery::parse("json").matches(&rec, None));
        assert!(FilterQuery::parse("chrome").matches(&rec, None));
        assert!(!FilterQuery::parse("get").matches(&rec, None));
    }
}
