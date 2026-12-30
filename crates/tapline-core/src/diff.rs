use similar::{ChangeTag, TextDiff};

use crate::body::{BodyStore, decode_body};
use crate::model::{HeaderEntry, TrafficRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffTag {
    Equal,
    Delete,
    Insert,
}

#[derive(Debug, Clone)]
pub struct DiffLine {
    pub tag: DiffTag,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct RecordDiff {
    pub left_id: u64,
    pub right_id: u64,
    pub left_title: String,
    pub right_title: String,
    pub request_headers: Vec<DiffLine>,
    pub request_body: Vec<DiffLine>,
    pub response_headers: Vec<DiffLine>,
    pub response_body: Vec<DiffLine>,
}

pub fn diff_records(
    left: &TrafficRecord,
    right: &TrafficRecord,
    bodies: &BodyStore,
) -> RecordDiff {
    let left_req_headers = format_headers_for_diff(
        &format!("{} {} {}", left.request.method, left.request.url, left.request.http_version),
        &left.request.headers,
    );
    let right_req_headers = format_headers_for_diff(
        &format!(
            "{} {} {}",
            right.request.method, right.request.url, right.request.http_version
        ),
        &right.request.headers,
    );

    let left_req_body = load_pretty_text(
        bodies,
        &left.request.body,
        left.request.content_type.as_deref(),
        left.request.content_encoding.as_deref(),
    );
    let right_req_body = load_pretty_text(
        bodies,
        &right.request.body,
        right.request.content_type.as_deref(),
        right.request.content_encoding.as_deref(),
    );

    let left_resp_headers = match &left.response {
        Some(r) => format_headers_for_diff(
            &format!("{} {} {}", r.http_version, r.status, r.reason),
            &r.headers,
        ),
        None => "(no response)".to_string(),
    };
    let right_resp_headers = match &right.response {
        Some(r) => format_headers_for_diff(
            &format!("{} {} {}", r.http_version, r.status, r.reason),
            &r.headers,
        ),
        None => "(no response)".to_string(),
    };

    let left_resp_body = match &left.response {
        Some(r) => load_pretty_text(
            bodies,
            &r.body,
            r.content_type.as_deref(),
            r.content_encoding.as_deref(),
        ),
        None => String::new(),
    };
    let right_resp_body = match &right.response {
        Some(r) => load_pretty_text(
            bodies,
            &r.body,
            r.content_type.as_deref(),
            r.content_encoding.as_deref(),
        ),
        None => String::new(),
    };

    RecordDiff {
        left_id: left.id,
        right_id: right.id,
        left_title: format!("#{} {} {}", left.id, left.request.method, left.request.path_and_query),
        right_title: format!(
            "#{} {} {}",
            right.id, right.request.method, right.request.path_and_query
        ),
        request_headers: compute_line_diff(&left_req_headers, &right_req_headers),
        request_body: compute_line_diff(&left_req_body, &right_req_body),
        response_headers: compute_line_diff(&left_resp_headers, &right_resp_headers),
        response_body: compute_line_diff(&left_resp_body, &right_resp_body),
    }
}

fn format_headers_for_diff(first_line: &str, headers: &[HeaderEntry]) -> String {
    let mut lines = Vec::with_capacity(headers.len() + 1);
    lines.push(first_line.to_string());
    let mut sorted: Vec<&HeaderEntry> = headers.iter().collect();
    sorted.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    for h in sorted {
        lines.push(format!("{}: {}", h.name, h.value));
    }
    lines.join("\n")
}

fn load_pretty_text(
    bodies: &BodyStore,
    body_ref: &crate::model::BodyRef,
    ct: Option<&str>,
    ce: Option<&str>,
) -> String {
    let Ok(bytes) = bodies.load(body_ref) else {
        return String::new();
    };
    let decoded = decode_body(bytes, ct, ce);
    decoded
        .pretty_text
        .or(decoded.text)
        .unwrap_or_else(|| format!("<binary {} bytes>", decoded.raw_bytes.len()))
}

pub fn compute_line_diff(left: &str, right: &str) -> Vec<DiffLine> {
    let diff = TextDiff::from_lines(left, right);
    let mut out = Vec::new();
    for change in diff.iter_all_changes() {
        let tag = match change.tag() {
            ChangeTag::Equal => DiffTag::Equal,
            ChangeTag::Delete => DiffTag::Delete,
            ChangeTag::Insert => DiffTag::Insert,
        };
        out.push(DiffLine {
            tag,
            old_line: change.old_index().map(|i| i + 1),
            new_line: change.new_index().map(|i| i + 1),
            text: change.value().trim_end_matches(['\r', '\n']).to_string(),
        });
    }
    out
}
