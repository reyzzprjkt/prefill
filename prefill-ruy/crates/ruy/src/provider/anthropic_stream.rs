use std::collections::BTreeMap;

use serde_json::Value;

use super::sse::SseEvent;
use super::{ChatResponse, StopReason, StreamEvent, parse_tool_json, str_at};
use crate::error::RuyError;
use crate::types::{ContentBlock, Message, Role, TokenUsage};

enum OpenBlock {
    Text(String),
    Thinking(String),
    ToolUse {
        id: String,
        name: String,
        json_buf: String,
    },
}

/// Pure incremental SSE decoder for Anthropic `/v1/messages` streams.
#[derive(Default)]
pub(crate) struct AnthropicStreamDecoder {
    open: BTreeMap<usize, OpenBlock>,
    completed: BTreeMap<usize, ContentBlock>,
    usage: TokenUsage,
    stop_reason: StopReason,
    saw_message_stop: bool,
}

impl AnthropicStreamDecoder {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push_event(&mut self, ev: &SseEvent) -> Result<Vec<StreamEvent>, RuyError> {
        let val: Value = serde_json::from_str(&ev.data)
            .map_err(|err| RuyError::Provider(format!("invalid Anthropic SSE JSON: {err}")))?;
        let kind = ev
            .event
            .as_deref()
            .or_else(|| val.get("type").and_then(Value::as_str))
            .unwrap_or("");
        let mut events = Vec::new();

        match kind {
            "message_start" => {
                if let Some(u) = val.pointer("/message/usage") {
                    self.usage.input = u64_or(u, "input_tokens", self.usage.input);
                    self.usage.output = u64_or(u, "output_tokens", self.usage.output);
                    self.usage.cache_read =
                        u64_or(u, "cache_read_input_tokens", self.usage.cache_read);
                    self.usage.cache_write =
                        u64_or(u, "cache_creation_input_tokens", self.usage.cache_write);
                    events.push(StreamEvent::Usage(self.usage));
                }
            }
            "content_block_start" => self.on_block_start(&val, &mut events)?,
            "content_block_delta" => self.on_block_delta(&val, &mut events),
            "content_block_stop" => self.on_block_stop(&val)?,
            "message_delta" => self.on_message_delta(&val, &mut events),
            "message_stop" => self.saw_message_stop = true,
            "error" => {
                let msg = val
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or(&ev.data);
                return Err(RuyError::Provider(msg.to_string()));
            }
            _ => {}
        }
        Ok(events)
    }

    pub(crate) fn finish(self) -> Result<ChatResponse, RuyError> {
        if !self.saw_message_stop {
            return Err(RuyError::Provider(
                "stream ended unexpectedly before message_stop".to_string(),
            ));
        }
        if !self.open.is_empty() {
            return Err(RuyError::Provider(
                "stream ended with unclosed content block".to_string(),
            ));
        }
        Ok(ChatResponse {
            message: Message {
                role: Role::Assistant,
                content: self.completed.into_values().collect(),
            },
            usage: self.usage,
            stop_reason: self.stop_reason,
        })
    }

    fn on_message_delta(&mut self, val: &Value, events: &mut Vec<StreamEvent>) {
        if let Some(out) = val.pointer("/usage/output_tokens").and_then(Value::as_u64) {
            self.usage.output = out;
            events.push(StreamEvent::Usage(self.usage));
        }
        if let Some(sr) = val.pointer("/delta/stop_reason").and_then(Value::as_str) {
            self.stop_reason = match sr {
                "end_turn" => StopReason::EndTurn,
                "tool_use" => StopReason::ToolUse,
                "max_tokens" => StopReason::MaxTokens,
                _ => StopReason::Other,
            };
        }
    }

    fn on_block_start(
        &mut self,
        val: &Value,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), RuyError> {
        let idx = val.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        let Some(block) = val.get("content_block") else {
            return Ok(());
        };
        match block.get("type").and_then(Value::as_str).unwrap_or("") {
            "text" => {
                let text = str_at(block, "text");
                if !text.is_empty() {
                    events.push(StreamEvent::TextDelta(text.clone()));
                }
                self.open.insert(idx, OpenBlock::Text(text));
            }
            "thinking" => {
                let thinking = str_at(block, "thinking");
                if !thinking.is_empty() {
                    events.push(StreamEvent::ThinkingDelta(thinking.clone()));
                }
                self.open.insert(idx, OpenBlock::Thinking(thinking));
            }
            "tool_use" => {
                let (id, name) = (str_at(block, "id"), str_at(block, "name"));
                if id.is_empty() || name.is_empty() {
                    return Err(RuyError::Provider(
                        "tool_use block missing id or name".to_string(),
                    ));
                }
                events.push(StreamEvent::ToolCallStart {
                    id: id.clone(),
                    name: name.clone(),
                });
                self.open.insert(
                    idx,
                    OpenBlock::ToolUse {
                        id,
                        name,
                        json_buf: String::new(),
                    },
                );
            }
            _ => {}
        }
        Ok(())
    }

    fn on_block_delta(&mut self, val: &Value, events: &mut Vec<StreamEvent>) {
        let idx = val.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        let (Some(delta), Some(open)) = (val.get("delta"), self.open.get_mut(&idx)) else {
            return;
        };
        match (delta.get("type").and_then(Value::as_str), open) {
            (Some("text_delta"), OpenBlock::Text(buf)) => {
                let s = str_at(delta, "text");
                buf.push_str(&s);
                events.push(StreamEvent::TextDelta(s));
            }
            (Some("thinking_delta"), OpenBlock::Thinking(buf)) => {
                let s = str_at(delta, "thinking");
                buf.push_str(&s);
                events.push(StreamEvent::ThinkingDelta(s));
            }
            (Some("input_json_delta"), OpenBlock::ToolUse { json_buf, .. }) => {
                json_buf.push_str(&str_at(delta, "partial_json"));
            }
            _ => {}
        }
    }

    fn on_block_stop(&mut self, val: &Value) -> Result<(), RuyError> {
        let idx = val.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        let Some(open) = self.open.remove(&idx) else {
            return Ok(());
        };
        let block = match open {
            OpenBlock::Text(text) => ContentBlock::Text { text },
            OpenBlock::Thinking(thinking) => ContentBlock::Thinking { thinking },
            OpenBlock::ToolUse { id, name, json_buf } => {
                let input = parse_tool_json(&name, &id, &json_buf)?;
                ContentBlock::ToolUse { id, name, input }
            }
        };
        self.completed.insert(idx, block);
        Ok(())
    }
}

fn u64_or(val: &Value, key: &str, default: u64) -> u64 {
    val.get(key).and_then(Value::as_u64).unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::AnthropicStreamDecoder;
    use crate::provider::sse::SseEvent;
    use crate::provider::{StopReason, StreamEvent};
    use crate::types::{ContentBlock, TokenUsage};

    fn ev(event: &str, data: &str) -> SseEvent {
        SseEvent {
            event: Some(event.to_string()),
            data: data.to_string(),
        }
    }

    #[test]
    fn decodes_thinking_text_tool_call_and_cache_usage() {
        let mut d = AnthropicStreamDecoder::new();
        let mut emitted = Vec::new();
        let frames = [
            ev(
                "message_start",
                r#"{"message":{"usage":{"input_tokens":12,"cache_read_input_tokens":900,"cache_creation_input_tokens":50}}}"#,
            ),
            ev(
                "content_block_start",
                r#"{"index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            ),
            ev(
                "content_block_delta",
                r#"{"index":0,"delta":{"type":"thinking_delta","thinking":"plan"}}"#,
            ),
            ev("content_block_stop", r#"{"index":0}"#),
            ev(
                "content_block_start",
                r#"{"index":1,"content_block":{"type":"text","text":""}}"#,
            ),
            ev(
                "content_block_delta",
                r#"{"index":1,"delta":{"type":"text_delta","text":"hi"}}"#,
            ),
            ev("content_block_stop", r#"{"index":1}"#),
            ev(
                "content_block_start",
                r#"{"index":2,"content_block":{"type":"tool_use","id":"tu_1","name":"read_file"}}"#,
            ),
            ev(
                "content_block_delta",
                r#"{"index":2,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}"#,
            ),
            ev(
                "content_block_delta",
                r#"{"index":2,"delta":{"type":"input_json_delta","partial_json":"\"a.rs\"}"}}"#,
            ),
            ev("content_block_stop", r#"{"index":2}"#),
            ev(
                "message_delta",
                r#"{"delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":33}}"#,
            ),
            ev("message_stop", r#"{}"#),
        ];
        for f in &frames {
            emitted.extend(d.push_event(f).unwrap());
        }
        let resp = d.finish().unwrap();
        assert_eq!(resp.stop_reason, StopReason::ToolUse);
        assert_eq!(
            resp.usage,
            TokenUsage {
                input: 12,
                output: 33,
                cache_read: 900,
                cache_write: 50,
            }
        );
        assert_eq!(resp.message.content.len(), 3);
        assert_eq!(
            resp.message.content[2],
            ContentBlock::ToolUse {
                id: "tu_1".into(),
                name: "read_file".into(),
                input: json!({ "path": "a.rs" }),
            }
        );
        assert!(emitted.contains(&StreamEvent::ThinkingDelta("plan".into())));
        assert!(emitted.contains(&StreamEvent::TextDelta("hi".into())));
        assert!(emitted.contains(&StreamEvent::ToolCallStart {
            id: "tu_1".into(),
            name: "read_file".into(),
        }));
    }

    #[test]
    fn rejects_truncated_eof_bad_json_and_error_event() {
        let mut eof = AnthropicStreamDecoder::new();
        eof.push_event(&ev(
            "content_block_start",
            r#"{"index":0,"content_block":{"type":"tool_use","id":"t","name":"bash"}}"#,
        ))
        .unwrap();
        eof.push_event(&ev(
            "content_block_delta",
            r#"{"index":0,"delta":{"type":"input_json_delta","partial_json":"{\"cmd\":"}}"#,
        ))
        .unwrap();
        assert!(eof.finish().is_err());

        let mut bad = AnthropicStreamDecoder::new();
        bad.push_event(&ev(
            "content_block_start",
            r#"{"index":0,"content_block":{"type":"tool_use","id":"t","name":"bash"}}"#,
        ))
        .unwrap();
        bad.push_event(&ev(
            "content_block_delta",
            r#"{"index":0,"delta":{"type":"input_json_delta","partial_json":"{oops"}}"#,
        ))
        .unwrap();
        assert!(
            bad.push_event(&ev("content_block_stop", r#"{"index":0}"#))
                .is_err()
        );

        let mut err = AnthropicStreamDecoder::new();
        assert!(
            err.push_event(&ev("error", r#"{"error":{"message":"overloaded"}}"#))
                .is_err()
        );
    }
}
