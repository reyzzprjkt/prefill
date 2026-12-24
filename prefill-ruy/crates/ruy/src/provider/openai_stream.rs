use std::collections::BTreeMap;

use serde_json::Value;

use super::sse::SseEvent;
use super::{ChatResponse, StopReason, StreamEvent, parse_tool_json};
use crate::error::RuyError;
use crate::types::{ContentBlock, Message, Role, TokenUsage};

#[derive(Default)]
struct PartialToolCall {
    id: String,
    name: String,
    args_buf: String,
    started: bool,
}

/// Pure incremental SSE decoder for OpenAI-compatible `/chat/completions` streams.
#[derive(Default)]
pub(crate) struct OpenAiStreamDecoder {
    text: String,
    thinking: String,
    tool_calls: BTreeMap<usize, PartialToolCall>,
    usage: TokenUsage,
    stop_reason: StopReason,
    saw_done: bool,
    saw_finish_reason: bool,
}

impl OpenAiStreamDecoder {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push_event(&mut self, ev: &SseEvent) -> Result<Vec<StreamEvent>, RuyError> {
        if ev.data.trim() == "[DONE]" {
            self.saw_done = true;
            return Ok(Vec::new());
        }
        let val: Value = serde_json::from_str(&ev.data)
            .map_err(|err| RuyError::Provider(format!("invalid OpenAI SSE JSON: {err}")))?;
        if let Some(err_val) = val.get("error") {
            let msg = err_val
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| err_val.to_string());
            return Err(RuyError::Provider(msg));
        }

        let mut events = Vec::new();
        if let Some(u) = val.get("usage").filter(|u| !u.is_null()) {
            let prompt = u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0);
            let cached = u
                .pointer("/prompt_tokens_details/cached_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let output = u
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            // OpenAI reports cached_tokens as a subset of prompt_tokens.
            self.usage.input = prompt.saturating_sub(cached);
            self.usage.cache_read = cached;
            self.usage.output = output;
            events.push(StreamEvent::Usage(self.usage));
        }

        if let Some(choice) = val.pointer("/choices/0") {
            if let Some(delta) = choice.get("delta") {
                if let Some(r) = delta
                    .get("reasoning_content")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    self.thinking.push_str(r);
                    events.push(StreamEvent::ThinkingDelta(r.to_string()));
                }
                if let Some(c) = delta
                    .get("content")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    self.text.push_str(c);
                    events.push(StreamEvent::TextDelta(c.to_string()));
                }
                if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                    self.push_tool_deltas(calls, &mut events);
                }
            }
            if let Some(sr) = choice.get("finish_reason").and_then(Value::as_str) {
                self.saw_finish_reason = true;
                self.stop_reason = match sr {
                    "stop" => StopReason::EndTurn,
                    "tool_calls" => StopReason::ToolUse,
                    "length" => StopReason::MaxTokens,
                    _ => StopReason::Other,
                };
            }
        }
        Ok(events)
    }

    pub(crate) fn finish(self) -> Result<ChatResponse, RuyError> {
        if !self.saw_done && !self.saw_finish_reason {
            return Err(RuyError::Provider(
                "stream ended unexpectedly before [DONE]".to_string(),
            ));
        }
        let mut content = Vec::new();
        if !self.thinking.is_empty() {
            content.push(ContentBlock::Thinking {
                thinking: self.thinking,
            });
        }
        if !self.text.is_empty() {
            content.push(ContentBlock::Text { text: self.text });
        }
        for (_, tc) in self.tool_calls {
            if tc.id.is_empty() || tc.name.is_empty() {
                return Err(RuyError::Provider(
                    "tool call stream missing id or name".to_string(),
                ));
            }
            let input = parse_tool_json(&tc.name, &tc.id, &tc.args_buf)?;
            content.push(ContentBlock::ToolUse {
                id: tc.id,
                name: tc.name,
                input,
            });
        }
        Ok(ChatResponse {
            message: Message {
                role: Role::Assistant,
                content,
            },
            usage: self.usage,
            stop_reason: self.stop_reason,
        })
    }

    fn push_tool_deltas(&mut self, calls: &[Value], events: &mut Vec<StreamEvent>) {
        for item in calls {
            let idx = item.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            let entry = self.tool_calls.entry(idx).or_default();
            if let Some(id) = item
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                entry.id = id.to_string();
            }
            if let Some(func) = item.get("function") {
                if let Some(name) = func.get("name").and_then(Value::as_str) {
                    entry.name.push_str(name);
                }
                if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                    entry.args_buf.push_str(args);
                }
            }
            if !entry.started && !entry.id.is_empty() && !entry.name.is_empty() {
                entry.started = true;
                events.push(StreamEvent::ToolCallStart {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::OpenAiStreamDecoder;
    use crate::provider::sse::SseEvent;
    use crate::provider::{StopReason, StreamEvent};
    use crate::types::{ContentBlock, TokenUsage};

    fn ev(data: &str) -> SseEvent {
        SseEvent {
            event: None,
            data: data.to_string(),
        }
    }

    #[test]
    fn reassembles_interleaved_tool_calls_and_usage() {
        let mut d = OpenAiStreamDecoder::new();
        let mut emitted = Vec::new();
        let frames = [
            ev(r#"{"choices":[{"delta":{"content":"ok "}}]}"#),
            ev(
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c0","function":{"name":"read_file","arguments":"{\"p\":"}}]}}]}"#,
            ),
            ev(
                r#"{"choices":[{"delta":{"tool_calls":[{"index":1,"id":"c1","function":{"name":"list_dir","arguments":"{"}}]}}]}"#,
            ),
            ev(
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"a\"}"}}]}}]}"#,
            ),
            ev(
                r#"{"choices":[{"delta":{"tool_calls":[{"index":1,"function":{"arguments":"}"}}]}}]}"#,
            ),
            ev(r#"{"choices":[{"finish_reason":"tool_calls"}]}"#),
            ev(
                r#"{"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":20,"prompt_tokens_details":{"cached_tokens":40}}}"#,
            ),
            ev("[DONE]"),
        ];
        for f in &frames {
            emitted.extend(d.push_event(f).unwrap());
        }
        let resp = d.finish().unwrap();
        assert_eq!(resp.stop_reason, StopReason::ToolUse);
        assert_eq!(
            resp.usage,
            TokenUsage {
                input: 60,
                output: 20,
                cache_read: 40,
                cache_write: 0,
            }
        );
        assert_eq!(
            resp.message.content[0],
            ContentBlock::Text { text: "ok ".into() }
        );
        assert_eq!(
            resp.message.content[1],
            ContentBlock::ToolUse {
                id: "c0".into(),
                name: "read_file".into(),
                input: json!({ "p": "a" }),
            }
        );
        assert_eq!(
            resp.message.content[2],
            ContentBlock::ToolUse {
                id: "c1".into(),
                name: "list_dir".into(),
                input: json!({}),
            }
        );
        assert!(emitted.contains(&StreamEvent::ToolCallStart {
            id: "c0".into(),
            name: "read_file".into(),
        }));
        assert!(emitted.contains(&StreamEvent::ToolCallStart {
            id: "c1".into(),
            name: "list_dir".into(),
        }));
    }

    #[test]
    fn rejects_truncated_eof_and_partial_tool_args() {
        let mut eof = OpenAiStreamDecoder::new();
        eof.push_event(&ev(r#"{"choices":[{"delta":{"content":"partial"}}]}"#))
            .unwrap();
        assert!(eof.finish().is_err());

        let mut bad = OpenAiStreamDecoder::new();
        bad.push_event(&ev(
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c0","function":{"name":"bash","arguments":"{\"cmd\":"}}]}}]}"#,
        ))
        .unwrap();
        bad.push_event(&ev("[DONE]")).unwrap();
        assert!(bad.finish().is_err());
    }
}
