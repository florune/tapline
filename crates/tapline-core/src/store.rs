use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::body::{BodyStore, decode_body, redact_headers};
use crate::filter::{FilterQuery, QuickFilter, SearchMatch, SearchOptions, search_records};
use crate::model::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: SessionId,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub record_count: usize,
}

#[derive(Debug, Clone)]
pub struct ProcessSummary {
    pub name: String,
    pub count: usize,
    pub error_count: usize,
}

#[derive(Debug, Clone)]
pub struct DomainNode {
    pub host: String,
    pub count: usize,
    pub error_count: usize,
    pub pinned: bool,
    pub focused: bool,
    pub ignored: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TrafficStats {
    pub total_in_session: usize,
    pub total_errors: usize,
    pub active_connections: u64,
    pub bytes_rx_total: u64,
    pub bytes_tx_total: u64,
    pub spilled_bytes: u64,
}

#[derive(Debug)]
struct SessionData {
    id: SessionId,
    name: String,
    created_at: DateTime<Utc>,
    records: VecDeque<TrafficRecord>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SessionSnapshot {
    name: String,
    records: Vec<TrafficRecord>,
}

pub struct TrafficStore {
    sessions: RwLock<Vec<SessionData>>,
    active_session: AtomicU64,
    next_record_id: AtomicU64,
    next_session_id: AtomicU64,
    version: AtomicU64,
    ring_limit: AtomicU64,
    active_connections: AtomicU64,
    bytes_rx_total: AtomicU64,
    bytes_tx_total: AtomicU64,
    pinned_hosts: RwLock<HashSet<String>>,
    focused_hosts: RwLock<HashSet<String>>,
    ignored_hosts: RwLock<HashSet<String>>,
    pub bodies: Arc<BodyStore>,
}

impl TrafficStore {
    pub fn new(bodies: Arc<BodyStore>, ring_limit: usize) -> Self {
        let initial = SessionData {
            id: 1,
            name: "Session 1".into(),
            created_at: Utc::now(),
            records: VecDeque::with_capacity(512),
        };
        Self {
            sessions: RwLock::new(vec![initial]),
            active_session: AtomicU64::new(1),
            next_record_id: AtomicU64::new(1),
            next_session_id: AtomicU64::new(2),
            version: AtomicU64::new(1),
            ring_limit: AtomicU64::new(ring_limit.max(100) as u64),
            active_connections: AtomicU64::new(0),
            bytes_rx_total: AtomicU64::new(0),
            bytes_tx_total: AtomicU64::new(0),
            pinned_hosts: RwLock::new(HashSet::new()),
            focused_hosts: RwLock::new(HashSet::new()),
            ignored_hosts: RwLock::new(HashSet::new()),
            bodies,
        }
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn bump_version(&self) {
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn set_ring_limit(&self, limit: usize) {
        self.ring_limit.store(limit.max(100) as u64, Ordering::Relaxed);
    }

    pub fn inc_connections(&self) {
        self.active_connections.fetch_add(1, Ordering::Relaxed);
        self.bump_version();
    }

    pub fn dec_connections(&self) {
        let _ = self
            .active_connections
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                Some(v.saturating_sub(1))
            });
        self.bump_version();
    }

    pub fn add_io_bytes(&self, tx: u64, rx: u64) {
        if tx > 0 {
            self.bytes_tx_total.fetch_add(tx, Ordering::Relaxed);
        }
        if rx > 0 {
            self.bytes_rx_total.fetch_add(rx, Ordering::Relaxed);
        }
    }

    pub fn active_session_id(&self) -> SessionId {
        self.active_session.load(Ordering::Relaxed)
    }

    pub fn set_active_session(&self, id: SessionId) {
        if self.sessions.read().iter().any(|s| s.id == id) {
            self.active_session.store(id, Ordering::Relaxed);
            self.bump_version();
        }
    }

    pub fn create_session(&self, name: Option<String>) -> SessionId {
        let id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        let label = name.unwrap_or_else(|| format!("Session {id}"));
        self.sessions.write().push(SessionData {
            id,
            name: label,
            created_at: Utc::now(),
            records: VecDeque::new(),
        });
        self.active_session.store(id, Ordering::Relaxed);
        self.bump_version();
        id
    }

    pub fn close_session(&self, id: SessionId) {
        let mut sessions = self.sessions.write();
        if sessions.len() <= 1 {
            return;
        }
        if let Some(pos) = sessions.iter().position(|s| s.id == id) {
            let removed = sessions.remove(pos);
            for rec in &removed.records {
                self.release_record_bodies(rec);
            }
            if self.active_session.load(Ordering::Relaxed) == id
                && let Some(first) = sessions.first()
            {
                self.active_session.store(first.id, Ordering::Relaxed);
            }
            self.bump_version();
        }
    }

    pub fn list_sessions(&self) -> Vec<SessionInfo> {
        self.sessions
            .read()
            .iter()
            .map(|s| SessionInfo {
                id: s.id,
                name: s.name.clone(),
                created_at: s.created_at,
                record_count: s.records.len(),
            })
            .collect()
    }

    pub fn next_id(&self) -> RecordId {
        self.next_record_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn insert_record(&self, mut record: TrafficRecord) -> RecordId {
        let sid = if record.session_id == 0 {
            self.active_session_id()
        } else {
            record.session_id
        };
        record.session_id = sid;
        if record.id == 0 {
            record.id = self.next_id();
        }
        let id = record.id;
        let limit = self.ring_limit.load(Ordering::Relaxed) as usize;
        let mut sessions = self.sessions.write();
        let target_idx = sessions
            .iter()
            .position(|s| s.id == sid)
            .unwrap_or(0);
        if let Some(sess) = sessions.get_mut(target_idx) {
            sess.records.push_back(record);
            while sess.records.len() > limit {
                if let Some(evicted) = sess.records.pop_front() {
                    self.release_record_bodies(&evicted);
                }
            }
        }
        drop(sessions);
        self.bump_version();
        id
    }

    pub fn update_record<F>(&self, id: RecordId, f: F) -> bool
    where
        F: FnOnce(&mut TrafficRecord),
    {
        let mut sessions = self.sessions.write();
        for sess in sessions.iter_mut() {
            if let Some(rec) = sess.records.iter_mut().rev().find(|r| r.id == id) {
                f(rec);
                drop(sessions);
                self.bump_version();
                return true;
            }
        }
        false
    }

    pub fn append_sse_events(&self, id: RecordId, events: Vec<SseEvent>) {
        if events.is_empty() {
            return;
        }
        self.update_record(id, |rec| {
            rec.protocol = Protocol::Sse;
            rec.sse_events.extend(events);
        });
    }

    pub fn append_ws_frame(&self, id: RecordId, frame: WsFrame) {
        self.update_record(id, |rec| {
            rec.protocol = Protocol::WebSocket;
            if rec.ws_frames.len() < 4096 {
                rec.ws_frames.push(frame);
            }
        });
    }

    pub fn get_record(&self, id: RecordId) -> Option<TrafficRecord> {
        let sessions = self.sessions.read();
        for sess in sessions.iter() {
            if let Some(rec) = sess.records.iter().rev().find(|r| r.id == id) {
                return Some(rec.clone());
            }
        }
        None
    }

    pub fn clear_active_session(&self) {
        let sid = self.active_session_id();
        let mut sessions = self.sessions.write();
        if let Some(sess) = sessions.iter_mut().find(|s| s.id == sid) {
            for rec in sess.records.drain(..) {
                self.release_record_bodies(&rec);
            }
        }
        drop(sessions);
        self.bump_version();
    }

    pub fn toggle_star(&self, id: RecordId) {
        self.update_record(id, |r| r.starred = !r.starred);
    }

    pub fn set_note(&self, id: RecordId, note: String) {
        self.update_record(id, |r| r.note = note);
    }

    pub fn set_color(&self, id: RecordId, color: RowColor) {
        self.update_record(id, |r| r.color = color);
    }

    pub fn toggle_pin_host(&self, host: &str) {
        let mut set = self.pinned_hosts.write();
        if !set.remove(host) {
            set.insert(host.to_string());
        }
        drop(set);
        self.bump_version();
    }

    pub fn toggle_focus_host(&self, host: &str) {
        let mut set = self.focused_hosts.write();
        if !set.remove(host) {
            set.insert(host.to_string());
        }
        drop(set);
        self.bump_version();
    }

    pub fn clear_focus(&self) {
        self.focused_hosts.write().clear();
        self.bump_version();
    }

    pub fn toggle_ignore_host(&self, host: &str) {
        let mut set = self.ignored_hosts.write();
        if !set.remove(host) {
            set.insert(host.to_string());
        }
        drop(set);
        self.bump_version();
    }

    pub fn clear_ignored(&self) {
        self.ignored_hosts.write().clear();
        self.bump_version();
    }

    pub fn snapshot_active_records(&self) -> Vec<TrafficRecord> {
        let sid = self.active_session_id();
        let sessions = self.sessions.read();
        sessions
            .iter()
            .find(|s| s.id == sid)
            .map(|s| s.records.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn filtered_records(
        &self,
        quick: QuickFilter,
        query: &FilterQuery,
        selected_app: Option<&str>,
        selected_host: Option<&str>,
    ) -> Vec<TrafficRecord> {
        let focused = self.focused_hosts.read().clone();
        let ignored = self.ignored_hosts.read().clone();
        let all = self.snapshot_active_records();
        all.into_iter()
            .filter(|rec| {
                if ignored.contains(&rec.request.host) {
                    return false;
                }
                if !focused.is_empty() && !focused.contains(&rec.request.host) {
                    return false;
                }
                if let Some(app) = selected_app
                    && !rec.app_label().eq_ignore_ascii_case(app)
                {
                    return false;
                }
                if let Some(host) = selected_host
                    && !rec.request.host.eq_ignore_ascii_case(host)
                {
                    return false;
                }
                if !quick.matches(rec) {
                    return false;
                }
                query.matches(rec, Some(&self.bodies))
            })
            .collect()
    }

    pub fn summarize_processes(&self) -> Vec<ProcessSummary> {
        let all = self.snapshot_active_records();
        let mut map: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for rec in &all {
            let entry = map.entry(rec.app_label().to_string()).or_default();
            entry.0 += 1;
            if rec.is_error() {
                entry.1 += 1;
            }
        }
        let mut out: Vec<ProcessSummary> = map
            .into_iter()
            .map(|(name, (count, error_count))| ProcessSummary {
                name,
                count,
                error_count,
            })
            .collect();
        out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        out
    }

    pub fn summarize_domains(&self) -> Vec<DomainNode> {
        let pinned = self.pinned_hosts.read().clone();
        let focused = self.focused_hosts.read().clone();
        let ignored = self.ignored_hosts.read().clone();
        let all = self.snapshot_active_records();
        let mut map: HashMap<String, (usize, usize)> = HashMap::new();
        for rec in &all {
            let entry = map.entry(rec.request.host.clone()).or_default();
            entry.0 += 1;
            if rec.is_error() {
                entry.1 += 1;
            }
        }
        let mut out: Vec<DomainNode> = map
            .into_iter()
            .map(|(host, (count, error_count))| DomainNode {
                pinned: pinned.contains(&host),
                focused: focused.contains(&host),
                ignored: ignored.contains(&host),
                host,
                count,
                error_count,
            })
            .collect();
        out.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.focused.cmp(&a.focused))
                .then_with(|| a.ignored.cmp(&b.ignored))
                .then_with(|| b.count.cmp(&a.count))
                .then_with(|| a.host.cmp(&b.host))
        });
        out
    }

    pub fn stats(&self) -> TrafficStats {
        let all = self.snapshot_active_records();
        let total_errors = all.iter().filter(|r| r.is_error()).count();
        TrafficStats {
            total_in_session: all.len(),
            total_errors,
            active_connections: self.active_connections.load(Ordering::Relaxed),
            bytes_rx_total: self.bytes_rx_total.load(Ordering::Relaxed),
            bytes_tx_total: self.bytes_tx_total.load(Ordering::Relaxed),
            spilled_bytes: self.bodies.spilled_bytes(),
        }
    }

    pub fn global_search(&self, opts: &SearchOptions) -> Vec<SearchMatch> {
        let all = self.snapshot_active_records();
        search_records(&all, &self.bodies, opts)
    }

    pub fn save_active_snapshot(&self, path: &Path) -> Result<()> {
        let sid = self.active_session_id();
        let sessions = self.sessions.read();
        let Some(sess) = sessions.iter().find(|s| s.id == sid) else {
            return Ok(());
        };
        let mut cloned = Vec::with_capacity(sess.records.len());
        for rec in &sess.records {
            let mut r = rec.clone();
            if let Ok(req_b) = self.bodies.load(&r.request.body) {
                r.request.body = if req_b.is_empty() {
                    BodyRef::Empty
                } else {
                    BodyRef::Inline(req_b)
                };
            }
            if let Some(resp) = &mut r.response
                && let Ok(resp_b) = self.bodies.load(&resp.body)
            {
                resp.body = if resp_b.is_empty() {
                    BodyRef::Empty
                } else {
                    BodyRef::Inline(resp_b)
                };
            }
            cloned.push(r);
        }
        let snap = SessionSnapshot {
            name: sess.name.clone(),
            records: cloned,
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_vec(&snap)?)?;
        Ok(())
    }

    pub fn load_snapshot_into_active(&self, path: &Path) -> Result<usize> {
        let raw = fs::read(path)?;
        let snap: SessionSnapshot = serde_json::from_slice(&raw)?;
        let count = snap.records.len();
        for mut rec in snap.records {
            if let BodyRef::Inline(b) = rec.request.body {
                rec.request.body = self.bodies.store(b);
            }
            if let Some(resp) = &mut rec.response
                && let BodyRef::Inline(b) = std::mem::take(&mut resp.body)
            {
                resp.body = self.bodies.store(b);
            }
            rec.id = 0;
            rec.session_id = self.active_session_id();
            self.insert_record(rec);
        }
        Ok(count)
    }

    pub fn export_har(&self, path: &Path, redact: bool) -> Result<usize> {
        let records = self.snapshot_active_records();
        let entries: Vec<Value> = records
            .iter()
            .map(|rec| {
                let req_headers = if redact {
                    redact_headers(&rec.request.headers)
                } else {
                    rec.request.headers.clone()
                };
                let req_body = self
                    .bodies
                    .load(&rec.request.body)
                    .ok()
                    .and_then(|b| {
                        decode_body(
                            b,
                            rec.request.content_type.as_deref(),
                            rec.request.content_encoding.as_deref(),
                        )
                        .text
                    })
                    .unwrap_or_default();

                let resp_json = match &rec.response {
                    Some(resp) => {
                        let resp_headers = if redact {
                            redact_headers(&resp.headers)
                        } else {
                            resp.headers.clone()
                        };
                        let resp_text = self
                            .bodies
                            .load(&resp.body)
                            .ok()
                            .and_then(|b| {
                                decode_body(
                                    b,
                                    resp.content_type.as_deref(),
                                    resp.content_encoding.as_deref(),
                                )
                                .text
                            })
                            .unwrap_or_default();
                        json!({
                            "status": resp.status,
                            "statusText": resp.reason,
                            "httpVersion": resp.http_version,
                            "headers": resp_headers.iter().map(|h| json!({"name": h.name, "value": h.value})).collect::<Vec<_>>(),
                            "cookies": [],
                            "content": {
                                "size": resp.raw_size,
                                "mimeType": resp.content_type.clone().unwrap_or_else(|| "application/octet-stream".into()),
                                "text": resp_text,
                            },
                            "redirectURL": "",
                            "headersSize": -1,
                            "bodySize": resp.raw_size,
                        })
                    }
                    None => json!({
                        "status": 0,
                        "statusText": rec.failure.as_ref().map(|f| f.message.clone()).unwrap_or_default(),
                        "httpVersion": "HTTP/1.1",
                        "headers": [],
                        "cookies": [],
                        "content": { "size": 0, "mimeType": "text/plain", "text": "" },
                        "redirectURL": "",
                        "headersSize": -1,
                        "bodySize": 0,
                    }),
                };

                json!({
                    "startedDateTime": rec.started_at.to_rfc3339(),
                    "time": rec.timing.total_ms.unwrap_or(0.0),
                    "request": {
                        "method": rec.request.method,
                        "url": rec.request.url,
                        "httpVersion": rec.request.http_version,
                        "headers": req_headers.iter().map(|h| json!({"name": h.name, "value": h.value})).collect::<Vec<_>>(),
                        "queryString": rec.request.query_params().into_iter().map(|(k, v)| json!({"name": k, "value": v})).collect::<Vec<_>>(),
                        "cookies": [],
                        "headersSize": -1,
                        "bodySize": rec.request.raw_size,
                        "postData": if req_body.is_empty() { Value::Null } else { json!({
                            "mimeType": rec.request.content_type.clone().unwrap_or_else(|| "text/plain".into()),
                            "text": req_body,
                        }) }
                    },
                    "response": resp_json,
                    "cache": {},
                    "timings": {
                        "dns": rec.timing.dns_ms.unwrap_or(-1.0),
                        "connect": rec.timing.tcp_ms.unwrap_or(-1.0),
                        "ssl": rec.timing.tls_ms.unwrap_or(-1.0),
                        "send": 0,
                        "wait": rec.timing.ttfb_ms.unwrap_or(0.0),
                        "receive": 0,
                    },
                    "_tapline": {
                        "app": rec.app_label(),
                        "protocol": rec.protocol.label(),
                        "note": rec.note,
                    }
                })
            })
            .collect();

        let har = json!({
            "log": {
                "version": "1.2",
                "creator": { "name": "Tapline", "version": env!("CARGO_PKG_VERSION") },
                "entries": entries,
            }
        });
        fs::write(path, serde_json::to_string_pretty(&har)?)?;
        Ok(records.len())
    }

    pub fn import_har(&self, path: &Path) -> Result<usize> {
        let raw = fs::read_to_string(path)?;
        let root: Value = serde_json::from_str(&raw)?;
        let entries = root
            .get("log")
            .and_then(|l| l.get("entries"))
            .and_then(|e| e.as_array())
            .ok_or_else(|| anyhow::anyhow!("Invalid HAR file: missing log.entries"))?;
        let mut count = 0;
        for entry in entries {
            let req = &entry["request"];
            let url_str = req["url"].as_str().unwrap_or("http://unknown/");
            let parsed = url::Url::parse(url_str).ok();
            let host = parsed
                .as_ref()
                .and_then(|u| u.host_str())
                .unwrap_or("unknown")
                .to_string();
            let scheme = parsed
                .as_ref()
                .map(|u| u.scheme().to_string())
                .unwrap_or_else(|| "http".into());
            let port = parsed
                .as_ref()
                .and_then(|u| u.port_or_known_default())
                .unwrap_or(80);
            let path_and_query = parsed
                .as_ref()
                .map(|u| match u.query() {
                    Some(q) => format!("{}?{q}", u.path()),
                    None => u.path().to_string(),
                })
                .unwrap_or_else(|| "/".into());
            let req_headers: Vec<HeaderEntry> = req["headers"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|h| {
                            Some(HeaderEntry::new(
                                h["name"].as_str()?,
                                h["value"].as_str()?,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let req_body_bytes = req["postData"]["text"]
                .as_str()
                .map(|s| Bytes::from(s.as_bytes().to_vec()))
                .unwrap_or_default();
            let req_raw_size = req_body_bytes.len();
            let req_ct = req["postData"]["mimeType"].as_str().map(str::to_string);

            let resp = &entry["response"];
            let status = resp["status"].as_u64().unwrap_or(0) as u16;
            let resp_headers: Vec<HeaderEntry> = resp["headers"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|h| {
                            Some(HeaderEntry::new(
                                h["name"].as_str()?,
                                h["value"].as_str()?,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let resp_ct = resp["content"]["mimeType"].as_str().map(str::to_string);
            let resp_body_bytes = resp["content"]["text"]
                .as_str()
                .map(|s| Bytes::from(s.as_bytes().to_vec()))
                .unwrap_or_default();
            let resp_raw_size = resp_body_bytes.len();
            let body_kind = crate::body::detect_body_kind(resp_ct.as_deref(), &resp_body_bytes);

            let started_at = entry["startedDateTime"]
                .as_str()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(Utc::now);

            let record = TrafficRecord {
                id: 0,
                session_id: self.active_session_id(),
                started_at,
                protocol: Protocol::Http1,
                state: if status > 0 {
                    RecordState::Completed
                } else {
                    RecordState::Failed
                },
                process: entry["_tapline"]["app"].as_str().map(|n| ProcessInfo {
                    pid: 0,
                    name: n.to_string(),
                    path: None,
                }),
                client_addr: "har-import".into(),
                request: RequestPart {
                    method: req["method"].as_str().unwrap_or("GET").to_string(),
                    scheme,
                    host,
                    port,
                    path_and_query,
                    url: url_str.to_string(),
                    http_version: req["httpVersion"].as_str().unwrap_or("HTTP/1.1").to_string(),
                    headers: req_headers,
                    body: self.bodies.store(req_body_bytes),
                    content_type: req_ct,
                    content_encoding: None,
                    raw_size: req_raw_size,
                },
                response: if status > 0 {
                    Some(ResponsePart {
                        status,
                        reason: resp["statusText"].as_str().unwrap_or("").to_string(),
                        http_version: resp["httpVersion"]
                            .as_str()
                            .unwrap_or("HTTP/1.1")
                            .to_string(),
                        headers: resp_headers,
                        body: self.bodies.store(resp_body_bytes),
                        content_type: resp_ct,
                        content_encoding: None,
                        raw_size: resp_raw_size,
                        body_kind,
                    })
                } else {
                    None
                },
                timing: TimingBreakdown {
                    total_ms: entry["time"].as_f64(),
                    ..Default::default()
                },
                failure: None,
                sse_events: Vec::new(),
                ws_frames: Vec::new(),
                rule_hits: Vec::new(),
                starred: false,
                note: entry["_tapline"]["note"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                color: RowColor::None,
                replayed_from: None,
            };
            self.insert_record(record);
            count += 1;
        }
        Ok(count)
    }

    fn release_record_bodies(&self, rec: &TrafficRecord) {
        self.bodies.release(&rec.request.body);
        if let Some(resp) = &rec.response {
            self.bodies.release(&resp.body);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_and_har_roundtrip() {
        let bodies = Arc::new(BodyStore::temp_default().unwrap());
        let store = TrafficStore::new(bodies, 100);
        let id = store.insert_record(TrafficRecord {
            id: 0,
            session_id: 0,
            started_at: Utc::now(),
            protocol: Protocol::Http1,
            state: RecordState::Completed,
            process: Some(ProcessInfo {
                pid: 42,
                name: "curl.exe".into(),
                path: None,
            }),
            client_addr: "127.0.0.1:12345".into(),
            request: RequestPart {
                method: "GET".into(),
                scheme: "https".into(),
                host: "api.tapline.dev".into(),
                port: 443,
                path_and_query: "/ping".into(),
                url: "https://api.tapline.dev/ping".into(),
                http_version: "HTTP/1.1".into(),
                headers: vec![HeaderEntry::new("Authorization", "Bearer topsecret12345")],
                body: BodyRef::Empty,
                content_type: None,
                content_encoding: None,
                raw_size: 0,
            },
            response: Some(ResponsePart {
                status: 200,
                reason: "OK".into(),
                http_version: "HTTP/1.1".into(),
                headers: vec![HeaderEntry::new("Content-Type", "application/json")],
                body: BodyRef::Inline(Bytes::from_static(br#"{"pong":true}"#)),
                content_type: Some("application/json".into()),
                content_encoding: None,
                raw_size: 13,
                body_kind: BodyKind::Json,
            }),
            timing: TimingBreakdown {
                total_ms: Some(12.5),
                ..Default::default()
            },
            failure: None,
            sse_events: vec![],
            ws_frames: vec![],
            rule_hits: vec![],
            starred: false,
            note: "test note".into(),
            color: RowColor::None,
            replayed_from: None,
        });
        assert_eq!(id, 1);

        let har_path = std::env::temp_dir().join(format!("tapline-{}.har", uuid::Uuid::new_v4()));
        assert_eq!(store.export_har(&har_path, true).unwrap(), 1);
        let har_text = fs::read_to_string(&har_path).unwrap();
        assert!(har_text.contains("[REDACTED]"));
        assert!(!har_text.contains("topsecret12345"));

        store.create_session(Some("Imported".into()));
        assert_eq!(store.import_har(&har_path).unwrap(), 1);
        assert_eq!(store.snapshot_active_records().len(), 1);
        let _ = fs::remove_file(&har_path);
    }
}
