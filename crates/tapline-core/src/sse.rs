use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::SseEvent;

/// Incremental Server-Sent Events parser that emits events as chunks arrive.
#[derive(Debug, Default)]
pub struct SseFeedParser {
    buffer: String,
    cur_event: Option<String>,
    cur_id: Option<String>,
    cur_data: Vec<String>,
    seq: usize,
}

impl SseFeedParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_chunk(&mut self, chunk: &[u8], elapsed_ms: u64) -> Vec<SseEvent> {
        let text = String::from_utf8_lossy(chunk);
        self.buffer.push_str(&text);
        let mut emitted = Vec::new();

        while let Some(pos) = self.buffer.find('\n') {
            let mut line = self.buffer.drain(..=pos).collect::<String>();
            if line.ends_with('\n') {
                line.pop();
            }
            if line.ends_with('\r') {
                line.pop();
            }

            if line.is_empty() {
                if let Some(ev) = self.flush_event(elapsed_ms) {
                    emitted.push(ev);
                }
                continue;
            }
            if line.starts_with(':') {
                // SSE comment / keep-alive heartbeat
                continue;
            }
            let (field, value) = match line.split_once(':') {
                Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
                None => (line.as_str(), ""),
            };
            match field {
                "event" => self.cur_event = Some(value.to_string()),
                "id" => self.cur_id = Some(value.to_string()),
                "data" => self.cur_data.push(value.to_string()),
                _ => {}
            }
        }
        emitted
    }

    pub fn finish(&mut self, elapsed_ms: u64) -> Option<SseEvent> {
        if !self.buffer.is_empty() {
            let tail = std::mem::take(&mut self.buffer);
            let trimmed = tail.trim_end_matches('\r');
            if let Some((f, v)) = trimmed.split_once(':') {
                let val = v.strip_prefix(' ').unwrap_or(v);
                if f == "data" {
                    self.cur_data.push(val.to_string());
                }
            }
        }
        self.flush_event(elapsed_ms)
    }

    fn flush_event(&mut self, elapsed_ms: u64) -> Option<SseEvent> {
        if self.cur_data.is_empty() && self.cur_event.is_none() {
            return None;
        }
        let data = self.cur_data.join("\n");
        self.cur_data.clear();
        let event = self.cur_event.take();
        let id = self.cur_id.take();
        let seq = self.seq;
        self.seq += 1;
        Some(SseEvent {
            seq,
            timestamp_ms: elapsed_ms,
            event,
            id,
            data,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LlmProvider {
    OpenAiChat,
    OpenAiResponses,
    Anthropic,
    Gemini,
    Unknown,
}

impl LlmProvider {
    pub fn label(self) -> &'static str {
        match self {
            LlmProvider::OpenAiChat => "OpenAI Chat",
            LlmProvider::OpenAiResponses => "OpenAI Responses",
            LlmProvider::Anthropic => "Anthropic",
            LlmProvider::Gemini => "Google Gemini",
            LlmProvider::Unknown => "Generic SSE",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssembledToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssembledLlmStream {
    pub provider: LlmProvider,
    pub model: Option<String>,
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<AssembledToolCall>,
    pub finish_reason: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub first_token_ms: Option<u64>,
    pub last_token_ms: Option<u64>,
    pub chunk_count: usize,
}

pub fn assemble_llm_stream(events: &[SseEvent]) -> AssembledLlmStream {
    let mut out = AssembledLlmStream {
        provider: LlmProvider::Unknown,
        model: None,
        content: String::new(),
        reasoning: String::new(),
        tool_calls: Vec::new(),
        finish_reason: None,
        input_tokens: None,
        output_tokens: None,
        first_token_ms: None,
        last_token_ms: None,
        chunk_count: events.len(),
    };

    for ev in events {
        let data = ev.data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            continue;
        };

        // 1. OpenAI Chat Completions (`choices[0].delta`)
        if let Some(choices) = v.get("choices").and_then(|c| c.as_array()) {
            out.provider = LlmProvider::OpenAiChat;
            if out.model.is_none() {
                out.model = v.get("model").and_then(|m| m.as_str()).map(str::to_string);
            }
            if let Some(choice) = choices.first() {
                if let Some(delta) = choice.get("delta") {
                    if let Some(c) = delta.get("content").and_then(|s| s.as_str()) {
                        record_token_time(&mut out, ev.timestamp_ms);
                        out.content.push_str(c);
                    }
                    if let Some(r) = delta
                        .get("reasoning_content")
                        .or_else(|| delta.get("reasoning"))
                        .and_then(|s| s.as_str())
                    {
                        record_token_time(&mut out, ev.timestamp_ms);
                        out.reasoning.push_str(r);
                    }
                    if let Some(tcs) = delta.get("tool_calls").and_then(|t| t.as_array()) {
                        for tc in tcs {
                            let idx = tc.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
                            while out.tool_calls.len() <= idx {
                                out.tool_calls.push(AssembledToolCall {
                                    id: String::new(),
                                    name: String::new(),
                                    arguments: String::new(),
                                });
                            }
                            let slot = &mut out.tool_calls[idx];
                            if let Some(id) = tc.get("id").and_then(|s| s.as_str()) {
                                slot.id = id.to_string();
                            }
                            if let Some(func) = tc.get("function") {
                                if let Some(n) = func.get("name").and_then(|s| s.as_str()) {
                                    slot.name.push_str(n);
                                }
                                if let Some(a) = func.get("arguments").and_then(|s| s.as_str()) {
                                    slot.arguments.push_str(a);
                                    record_token_time(&mut out, ev.timestamp_ms);
                                }
                            }
                        }
                    }
                }
                if let Some(fr) = choice.get("finish_reason").and_then(|s| s.as_str()) {
                    out.finish_reason = Some(fr.to_string());
                }
            }
            if let Some(usage) = v.get("usage") {
                out.input_tokens = usage.get("prompt_tokens").and_then(|n| n.as_u64());
                out.output_tokens = usage.get("completion_tokens").and_then(|n| n.as_u64());
            }
            continue;
        }

        // 2. OpenAI Responses API (`type: "response.output_text.delta"`, etc.)
        if let Some(ev_type) = v.get("type").and_then(|t| t.as_str()) {
            if ev_type.starts_with("response.") {
                out.provider = LlmProvider::OpenAiResponses;
                if ev_type == "response.output_text.delta"
                    && let Some(d) = v.get("delta").and_then(|s| s.as_str())
                {
                    record_token_time(&mut out, ev.timestamp_ms);
                    out.content.push_str(d);
                } else if ev_type.contains("reasoning")
                    && let Some(d) = v.get("delta").and_then(|s| s.as_str())
                {
                    record_token_time(&mut out, ev.timestamp_ms);
                    out.reasoning.push_str(d);
                } else if ev_type == "response.function_call_arguments.delta"
                    && let Some(d) = v.get("delta").and_then(|s| s.as_str())
                {
                    record_token_time(&mut out, ev.timestamp_ms);
                    if let Some(last) = out.tool_calls.last_mut() {
                        last.arguments.push_str(d);
                    }
                } else if ev_type == "response.output_item.added"
                    && let Some(item) = v.get("item")
                    && item.get("type").and_then(|s| s.as_str()) == Some("function_call")
                {
                    out.tool_calls.push(AssembledToolCall {
                        id: item
                            .get("call_id")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string(),
                        name: item
                            .get("name")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string(),
                        arguments: String::new(),
                    });
                } else if let Some(resp) = v.get("response") {
                    if out.model.is_none() {
                        out.model = resp
                            .get("model")
                            .and_then(|m| m.as_str())
                            .map(str::to_string);
                    }
                    if let Some(usage) = resp.get("usage") {
                        out.input_tokens = usage.get("input_tokens").and_then(|n| n.as_u64());
                        out.output_tokens = usage.get("output_tokens").and_then(|n| n.as_u64());
                    }
                    if let Some(status) = resp.get("status").and_then(|s| s.as_str()) {
                        out.finish_reason = Some(status.to_string());
                    }
                }
                continue;
            }

            // 3. Anthropic Messages API (`message_start`, `content_block_delta`, etc.)
            if matches!(
                ev_type,
                "message_start"
                    | "content_block_start"
                    | "content_block_delta"
                    | "content_block_stop"
                    | "message_delta"
                    | "message_stop"
            ) {
                out.provider = LlmProvider::Anthropic;
                match ev_type {
                    "message_start" => {
                        if let Some(msg) = v.get("message") {
                            out.model = msg
                                .get("model")
                                .and_then(|m| m.as_str())
                                .map(str::to_string);
                            if let Some(u) = msg.get("usage") {
                                out.input_tokens = u.get("input_tokens").and_then(|n| n.as_u64());
                            }
                        }
                    }
                    "content_block_start" => {
                        if let Some(cb) = v.get("content_block")
                            && cb.get("type").and_then(|s| s.as_str()) == Some("tool_use")
                        {
                            out.tool_calls.push(AssembledToolCall {
                                id: cb
                                    .get("id")
                                    .and_then(|s| s.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                name: cb
                                    .get("name")
                                    .and_then(|s| s.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                arguments: String::new(),
                            });
                        }
                    }
                    "content_block_delta" => {
                        if let Some(delta) = v.get("delta") {
                            match delta.get("type").and_then(|s| s.as_str()) {
                                Some("text_delta") => {
                                    if let Some(t) = delta.get("text").and_then(|s| s.as_str()) {
                                        record_token_time(&mut out, ev.timestamp_ms);
                                        out.content.push_str(t);
                                    }
                                }
                                Some("thinking_delta") => {
                                    if let Some(t) = delta.get("thinking").and_then(|s| s.as_str())
                                    {
                                        record_token_time(&mut out, ev.timestamp_ms);
                                        out.reasoning.push_str(t);
                                    }
                                }
                                Some("input_json_delta") => {
                                    if let Some(j) =
                                        delta.get("partial_json").and_then(|s| s.as_str())
                                    {
                                        record_token_time(&mut out, ev.timestamp_ms);
                                        if let Some(last) = out.tool_calls.last_mut() {
                                            last.arguments.push_str(j);
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    "message_delta" => {
                        if let Some(fr) = v
                            .get("delta")
                            .and_then(|d| d.get("stop_reason"))
                            .and_then(|s| s.as_str())
                        {
                            out.finish_reason = Some(fr.to_string());
                        }
                        if let Some(u) = v.get("usage") {
                            out.output_tokens = u.get("output_tokens").and_then(|n| n.as_u64());
                        }
                    }
                    _ => {}
                }
                continue;
            }
        }

        // 4. Google Gemini (`candidates[0].content.parts`)
        if let Some(candidates) = v.get("candidates").and_then(|c| c.as_array()) {
            out.provider = LlmProvider::Gemini;
            if out.model.is_none() {
                out.model = v
                    .get("modelVersion")
                    .and_then(|m| m.as_str())
                    .map(str::to_string);
            }
            if let Some(cand) = candidates.first() {
                if let Some(parts) = cand
                    .get("content")
                    .and_then(|c| c.get("parts"))
                    .and_then(|p| p.as_array())
                {
                    for part in parts {
                        let is_thought = part
                            .get("thought")
                            .and_then(|b| b.as_bool())
                            .unwrap_or(false);
                        if let Some(t) = part.get("text").and_then(|s| s.as_str()) {
                            record_token_time(&mut out, ev.timestamp_ms);
                            if is_thought {
                                out.reasoning.push_str(t);
                            } else {
                                out.content.push_str(t);
                            }
                        }
                        if let Some(fc) = part.get("functionCall") {
                            out.tool_calls.push(AssembledToolCall {
                                id: String::new(),
                                name: fc
                                    .get("name")
                                    .and_then(|s| s.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                arguments: fc
                                    .get("args")
                                    .map(|a| a.to_string())
                                    .unwrap_or_default(),
                            });
                        }
                    }
                }
                if let Some(fr) = cand.get("finishReason").and_then(|s| s.as_str()) {
                    out.finish_reason = Some(fr.to_string());
                }
            }
            if let Some(um) = v.get("usageMetadata") {
                out.input_tokens = um.get("promptTokenCount").and_then(|n| n.as_u64());
                out.output_tokens = um.get("candidatesTokenCount").and_then(|n| n.as_u64());
            }
        }
    }

    out
}

fn record_token_time(out: &mut AssembledLlmStream, ts_ms: u64) {
    if out.first_token_ms.is_none() {
        out.first_token_ms = Some(ts_ms);
    }
    out.last_token_ms = Some(ts_ms);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openai_sse_and_assembles() {
        let mut parser = SseFeedParser::new();
        let mut events = Vec::new();
        events.extend(parser.push_chunk(
            b"data: {\"model\":\"gpt-4.1\",\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
            120,
        ));
        events.extend(parser.push_chunk(
            b"data: {\"model\":\"gpt-4.1\",\"choices\":[{\"delta\":{\"content\":\"Tapline!\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
            280,
        ));
        let assembled = assemble_llm_stream(&events);
        assert_eq!(assembled.provider, LlmProvider::OpenAiChat);
        assert_eq!(assembled.model.as_deref(), Some("gpt-4.1"));
        assert_eq!(assembled.content, "Hello Tapline!");
        assert_eq!(assembled.first_token_ms, Some(120));
        assert_eq!(assembled.last_token_ms, Some(280));
        assert_eq!(assembled.finish_reason.as_deref(), Some("stop"));
    }

    #[test]
    fn parses_anthropic_thinking_and_text() {
        let mut parser = SseFeedParser::new();
        let raw = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-sonnet-4\",\"usage\":{\"input_tokens\":100}}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Let me think...\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Done!\"}}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":12}}\n\n"
        );
        let events = parser.push_chunk(raw.as_bytes(), 95);
        let assembled = assemble_llm_stream(&events);
        assert_eq!(assembled.provider, LlmProvider::Anthropic);
        assert_eq!(assembled.reasoning, "Let me think...");
        assert_eq!(assembled.content, "Done!");
        assert_eq!(assembled.input_tokens, Some(100));
        assert_eq!(assembled.output_tokens, Some(12));
    }
}
