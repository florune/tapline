use anyhow::{Result, anyhow};
use base64::Engine as _;
use chrono::{DateTime, Local, Utc};
use serde_json::Value;

use crate::model::{HeaderEntry, RequestPart};

pub fn base64_encode(input: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(input.as_bytes())
}

pub fn base64_decode(input: &str) -> Result<String> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&cleaned)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&cleaned))
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(&cleaned))
        .map_err(|e| anyhow!("Invalid Base64: {e}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn url_encode(input: &str) -> String {
    urlencoding::encode(input).into_owned()
}

pub fn url_decode(input: &str) -> Result<String> {
    urlencoding::decode(input)
        .map(|s| s.into_owned())
        .map_err(|e| anyhow!("Invalid URL encoding: {e}"))
}

pub fn unicode_unescape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 6 <= bytes.len() && &bytes[i..i + 2] == b"\\u" {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 2..i + 6])
                && let Ok(code) = u32::from_str_radix(hex_str, 16)
                && let Some(ch) = char::from_u32(code)
            {
                out.push(ch);
                i += 6;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn decode_timestamp(input: &str) -> Result<String> {
    let trimmed = input.trim();
    let num: i64 = trimmed
        .parse()
        .map_err(|_| anyhow!("Expected integer Unix timestamp"))?;
    let dt_utc = if num.abs() >= 1_000_000_000_000_000 {
        DateTime::<Utc>::from_timestamp_micros(num)
    } else if num.abs() >= 1_000_000_000_000 {
        DateTime::<Utc>::from_timestamp_millis(num)
    } else {
        DateTime::<Utc>::from_timestamp(num, 0)
    }
    .ok_or_else(|| anyhow!("Timestamp out of range"))?;
    let local: DateTime<Local> = dt_utc.into();
    Ok(format!(
        "Local: {}\nUTC:   {}",
        local.format("%Y-%m-%d %H:%M:%S%.3f %:z"),
        dt_utc.to_rfc3339()
    ))
}

#[derive(Debug, Clone)]
pub struct DecodedJwt {
    pub header_pretty: String,
    pub payload_pretty: String,
    pub expired: Option<bool>,
    pub expires_at: Option<String>,
}

pub fn decode_jwt(token: &str) -> Option<DecodedJwt> {
    let cleaned = token
        .trim()
        .strip_prefix("Bearer ")
        .or_else(|| token.trim().strip_prefix("bearer "))
        .unwrap_or(token.trim());
    let parts: Vec<&str> = cleaned.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let h_str = base64_decode(parts[0]).ok()?;
    let p_str = base64_decode(parts[1]).ok()?;
    let h_val: Value = serde_json::from_str(&h_str).ok()?;
    let p_val: Value = serde_json::from_str(&p_str).ok()?;

    let mut expired = None;
    let mut expires_at = None;
    if let Some(exp) = p_val.get("exp").and_then(|v| v.as_i64())
        && let Some(dt) = DateTime::<Utc>::from_timestamp(exp, 0)
    {
        expired = Some(dt < Utc::now());
        let local: DateTime<Local> = dt.into();
        expires_at = Some(local.format("%Y-%m-%d %H:%M:%S %:z").to_string());
    }

    Some(DecodedJwt {
        header_pretty: serde_json::to_string_pretty(&h_val).ok()?,
        payload_pretty: serde_json::to_string_pretty(&p_val).ok()?,
        expired,
        expires_at,
    })
}

pub fn format_hex_dump(bytes: &[u8], max_bytes: usize) -> String {
    let slice = &bytes[..bytes.len().min(max_bytes)];
    let mut out = String::new();
    for (row_idx, chunk) in slice.chunks(16).enumerate() {
        let offset = row_idx * 16;
        out.push_str(&format!("{offset:08x}  "));
        for i in 0..16 {
            if i == 8 {
                out.push(' ');
            }
            if let Some(&b) = chunk.get(i) {
                out.push_str(&format!("{b:02x} "));
            } else {
                out.push_str("   ");
            }
        }
        out.push_str(" |");
        for &b in chunk {
            let ch = if (0x20..=0x7e).contains(&b) {
                b as char
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push_str("|\n");
    }
    if bytes.len() > max_bytes {
        out.push_str(&format!(
            "\n... truncated ({} total bytes, showing first {max_bytes}) ...",
            bytes.len()
        ));
    }
    out
}

/// Simple JSONPath setter supporting dot and array index notation like `$.user.name` or `$.items[0].price`.
pub fn json_path_set(root: &mut Value, path: &str, new_val: Value) -> bool {
    let trimmed = path.trim().strip_prefix('$').unwrap_or(path.trim());
    let trimmed = trimmed.strip_prefix('.').unwrap_or(trimmed);
    if trimmed.is_empty() {
        *root = new_val;
        return true;
    }

    let tokens = parse_json_path_tokens(trimmed);
    if tokens.is_empty() {
        return false;
    }

    let mut cur = root;
    for tok in &tokens[..tokens.len() - 1] {
        match tok {
            PathToken::Key(k) => {
                let Some(next) = cur.get_mut(k.as_str()) else {
                    return false;
                };
                cur = next;
            }
            PathToken::Index(i) => {
                let Some(next) = cur.get_mut(*i) else {
                    return false;
                };
                cur = next;
            }
        }
    }

    match tokens.last().unwrap() {
        PathToken::Key(k) => {
            if let Some(obj) = cur.as_object_mut() {
                obj.insert(k.clone(), new_val);
                true
            } else {
                false
            }
        }
        PathToken::Index(i) => {
            if let Some(arr) = cur.as_array_mut()
                && *i < arr.len()
            {
                arr[*i] = new_val;
                true
            } else {
                false
            }
        }
    }
}

enum PathToken {
    Key(String),
    Index(usize),
}

fn parse_json_path_tokens(path: &str) -> Vec<PathToken> {
    let mut tokens = Vec::new();
    for segment in path.split('.') {
        if segment.is_empty() {
            continue;
        }
        if let Some((head, rest)) = segment.split_once('[') {
            if !head.is_empty() {
                tokens.push(PathToken::Key(head.to_string()));
            }
            for bracket in rest.split('[') {
                if let Some(idx_str) = bracket.strip_suffix(']')
                    && let Ok(idx) = idx_str.parse::<usize>()
                {
                    tokens.push(PathToken::Index(idx));
                }
            }
        } else {
            tokens.push(PathToken::Key(segment.to_string()));
        }
    }
    tokens
}

pub fn to_curl(req: &RequestPart, body_text: Option<&str>) -> String {
    let mut parts = vec![format!("curl -X {} {}", req.method, shell_quote(&req.url))];
    for h in &req.headers {
        if h.name.eq_ignore_ascii_case("content-length") || h.name.eq_ignore_ascii_case("host") {
            continue;
        }
        parts.push(format!(
            "-H {}",
            shell_quote(&format!("{}: {}", h.name, h.value))
        ));
    }
    if let Some(body) = body_text
        && !body.is_empty()
    {
        parts.push(format!("--data-raw {}", shell_quote(body)));
    }
    parts.join(" \\\n  ")
}

pub fn to_fetch_js(req: &RequestPart, body_text: Option<&str>) -> String {
    let mut header_map = serde_json::Map::new();
    for h in &req.headers {
        if !h.name.eq_ignore_ascii_case("content-length") && !h.name.eq_ignore_ascii_case("host") {
            header_map.insert(h.name.clone(), Value::String(h.value.clone()));
        }
    }
    let headers_json =
        serde_json::to_string_pretty(&Value::Object(header_map)).unwrap_or_else(|_| "{}".into());
    let body_line = match body_text {
        Some(b) if !b.is_empty() => {
            format!(",\n  body: {}", serde_json::to_string(b).unwrap_or_default())
        }
        _ => String::new(),
    };
    format!(
        "const res = await fetch({}, {{\n  method: {},\n  headers: {}{}\n}});\nconsole.log(await res.text());",
        serde_json::to_string(&req.url).unwrap_or_default(),
        serde_json::to_string(&req.method).unwrap_or_default(),
        headers_json.replace('\n', "\n  "),
        body_line
    )
}

pub fn to_go_http(req: &RequestPart, body_text: Option<&str>) -> String {
    let mut out = String::from("package main\n\nimport (\n\t\"fmt\"\n\t\"io\"\n\t\"net/http\"\n");
    let has_body = body_text.is_some_and(|b| !b.is_empty());
    if has_body {
        out.push_str("\t\"strings\"\n");
    }
    out.push_str(")\n\nfunc main() {\n");
    if let Some(b) = body_text
        && !b.is_empty()
    {
        out.push_str(&format!(
            "\tbody := strings.NewReader({})\n\treq, _ := http.NewRequest({}, {}, body)\n",
            serde_json::to_string(b).unwrap_or_default(),
            serde_json::to_string(&req.method).unwrap_or_default(),
            serde_json::to_string(&req.url).unwrap_or_default(),
        ));
    } else {
        out.push_str(&format!(
            "\treq, _ := http.NewRequest({}, {}, nil)\n",
            serde_json::to_string(&req.method).unwrap_or_default(),
            serde_json::to_string(&req.url).unwrap_or_default(),
        ));
    }
    for h in &req.headers {
        if !h.name.eq_ignore_ascii_case("content-length") && !h.name.eq_ignore_ascii_case("host") {
            out.push_str(&format!(
                "\treq.Header.Set({}, {})\n",
                serde_json::to_string(&h.name).unwrap_or_default(),
                serde_json::to_string(&h.value).unwrap_or_default()
            ));
        }
    }
    out.push_str(
        "\tresp, err := http.DefaultClient.Do(req)\n\tif err != nil {\n\t\tpanic(err)\n\t}\n\tdefer resp.Body.Close()\n\tdata, _ := io.ReadAll(resp.Body)\n\tfmt.Println(resp.Status, string(data))\n}\n",
    );
    out
}

pub fn to_python_requests(req: &RequestPart, body_text: Option<&str>) -> String {
    let mut lines = vec![
        "import requests".to_string(),
        String::new(),
        format!("url = {:?}", req.url),
        "headers = {".to_string(),
    ];
    for h in &req.headers {
        if !h.name.eq_ignore_ascii_case("content-length") && !h.name.eq_ignore_ascii_case("host") {
            lines.push(format!("    {:?}: {:?},", h.name, h.value));
        }
    }
    lines.push("}".to_string());
    if let Some(b) = body_text
        && !b.is_empty()
    {
        lines.push(format!("data = {:?}", b));
        lines.push(format!(
            "resp = requests.request({:?}, url, headers=headers, data=data)",
            req.method
        ));
    } else {
        lines.push(format!(
            "resp = requests.request({:?}, url, headers=headers)",
            req.method
        ));
    }
    lines.push("print(resp.status_code, resp.text)".to_string());
    lines.join("\n")
}

pub fn find_jwt_in_headers(headers: &[HeaderEntry]) -> Option<DecodedJwt> {
    for h in headers {
        if let Some(jwt) = decode_jwt(&h.value) {
            return Some(jwt);
        }
    }
    None
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codec_roundtrips() {
        assert_eq!(base64_decode(&base64_encode("tapline")).unwrap(), "tapline");
        assert_eq!(url_decode(&url_encode("a=1&b=中")).unwrap(), "a=1&b=中");
        assert_eq!(unicode_unescape(r"\u4e2d\u6587"), "中文");
        assert!(decode_timestamp("1700000000").unwrap().contains("2023-11-14"));
    }

    #[test]
    fn json_path_mutation_works() {
        let mut v = json!({"user": {"name": "old", "roles": ["a", "b"]}});
        assert!(json_path_set(&mut v, "$.user.name", json!("new")));
        assert!(json_path_set(&mut v, "$.user.roles[1]", json!("admin")));
        assert_eq!(v["user"]["name"], "new");
        assert_eq!(v["user"]["roles"][1], "admin");
    }
}
