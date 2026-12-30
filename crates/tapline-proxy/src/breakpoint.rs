use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use tapline_core::{BreakpointPhase, HeaderEntry, RecordId};
use tokio::sync::oneshot;

#[derive(Debug, Clone)]
pub struct PendingBreakpoint {
    pub id: u64,
    pub record_id: RecordId,
    pub rule_name: String,
    pub phase: BreakpointPhase,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub headers: Vec<HeaderEntry>,
    pub body_text: String,
}

#[derive(Debug, Clone)]
pub enum BreakpointDecision {
    ResumeOriginal,
    ResumeModified {
        status: Option<u16>,
        headers: Vec<HeaderEntry>,
        body: Vec<u8>,
    },
    Abort,
    MockResponse {
        status: u16,
        headers: Vec<HeaderEntry>,
        body: Vec<u8>,
    },
}

struct WaitingEntry {
    info: PendingBreakpoint,
    tx: oneshot::Sender<BreakpointDecision>,
}

pub struct BreakpointBroker {
    next_id: AtomicU64,
    waiting: Mutex<HashMap<u64, WaitingEntry>>,
}

impl BreakpointBroker {
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            waiting: Mutex::new(HashMap::new()),
        }
    }

    pub async fn pause(
        &self,
        record_id: RecordId,
        rule_name: String,
        phase: BreakpointPhase,
        method: String,
        url: String,
        status: Option<u16>,
        headers: Vec<HeaderEntry>,
        body_text: String,
    ) -> BreakpointDecision {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        let info = PendingBreakpoint {
            id,
            record_id,
            rule_name,
            phase,
            method,
            url,
            status,
            headers,
            body_text,
        };
        self.waiting.lock().insert(id, WaitingEntry { info, tx });
        rx.await.unwrap_or(BreakpointDecision::ResumeOriginal)
    }

    pub fn list_pending(&self) -> Vec<PendingBreakpoint> {
        let map = self.waiting.lock();
        let mut items: Vec<PendingBreakpoint> = map.values().map(|e| e.info.clone()).collect();
        items.sort_by_key(|i| i.id);
        items
    }

    pub fn resolve(&self, id: u64, decision: BreakpointDecision) -> bool {
        if let Some(entry) = self.waiting.lock().remove(&id) {
            let _ = entry.tx.send(decision);
            true
        } else {
            false
        }
    }

    pub fn resume_all(&self) {
        let drained: Vec<WaitingEntry> = self.waiting.lock().drain().map(|(_, v)| v).collect();
        for entry in drained {
            let _ = entry.tx.send(BreakpointDecision::ResumeOriginal);
        }
    }
}

impl Default for BreakpointBroker {
    fn default() -> Self {
        Self::new()
    }
}
