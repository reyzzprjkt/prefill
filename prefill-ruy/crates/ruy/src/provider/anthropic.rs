use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::anthropic_stream::AnthropicStreamDecoder;
use super::sse::SseParser;
use super::{
    ChatRequest, ChatResponse, StreamEvent, emit_events, sanitize_base_url, send_with_retry,
};
use crate::config::SecretString;
use crate::error::RuyError;
use crate::types::{ContentBlock, Message, ReasoningEffort, Role};

const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Anthropic native `/v1/messages` streaming provider.
#[derive(Debug, Clone)]
pub struct AnthropicProvider {
    client: reqwest::Client,
    base_url: String,
    model: String,
    api_key: SecretString,
}

impl AnthropicProvider {
    pub fn new(
        client: reqwest::Client,
        base_url: String,
        model: String,
        api_key: SecretString,
    ) -> Self {
        Self {
            client,
            base_url,
            model,
            api_key,
        }
    }

    pub async fn stream_chat(
        &self,
        req: &ChatRequest,
        tx: &mpsc::Sender<StreamEvent>,
    ) -> Result<ChatResponse, RuyError> {
        let url = format!("{}/v1/messages", sanitize_base_url(&self.base_url));
        let body = build_request_body(&self.model, req);
        let mut resp = send_with_retry(|| {
            self.client
                .post(&url)
                .header("x-api-key", self.api_key.expose())
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("content-type", "application/json")
                .json(&body)
        })
        .await?;

        let mut parser = SseParser::new();
        let mut decoder = AnthropicStreamDecoder::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|err| RuyError::Provider(format!("stream read error: {err}")))?
        {
            for ev in parser.push(&chunk) {
                emit_events(tx, decoder.push_event(&ev)?).await?;
            }
        }
        if let Some(ev) = parser.finish() {
            emit_events(tx, decoder.push_event(&ev)?).await?;
        }
        decoder.finish()
    }
}

pub(crate) fn build_request_body(model: &str, req: &ChatRequest) -> Value {
    let budget = match req.reasoning {
        ReasoningEffort::Off => None,
        ReasoningEffort::Low => Some(2048_u32),
        ReasoningEffort::Medium => Some(8192_u32),
        ReasoningEffort::High => Some(16384_u32),
    };
    let max_tokens = budget.map_or(req.max_tokens, |b| req.max_tokens.max(b.saturating_add(1)));
    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "stream": true,
        "messages": build_messages(&req.messages),
    });

    if let Some(obj) = body.as_object_mut() {
        if !req.system.is_empty() {
            obj.insert(
                "system".to_string(),
                json!([{
                    "type": "text",
                    "text": req.system,
                    "cache_control": { "type": "ephemeral" },
                }]),
            );
        }
        if !req.tools.is_empty() {
            let mut tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.input_schema,
                    })
                })
                .collect();
            if let Some(last) = tools.last_mut().and_then(Value::as_object_mut) {
                last.insert("cache_control".to_string(), json!({ "type": "ephemeral" }));
            }
            obj.insert("tools".to_string(), Value::Array(tools));
        }
        if let Some(b) = budget {
            obj.insert(
                "thinking".to_string(),
                json!({ "type": "enabled", "budget_tokens": b }),
            );
        }
    }
    body
}

fn build_messages(messages: &[Message]) -> Value {
    let users: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| m.role == Role::User)
        .map(|(i, _)| i)
        .collect();
    let cache_idx = (users.len() >= 2).then(|| users[users.len() - 2]);

    let out: Vec<Value> = messages
        .iter()
        .enumerate()
        .map(|(i, msg)| {
            let mut blocks: Vec<Value> = msg.content.iter().map(encode_block).collect();
            if Some(i) == cache_idx
                && let Some(last) = blocks.last_mut().and_then(Value::as_object_mut)
            {
                last.insert("cache_control".to_string(), json!({ "type": "ephemeral" }));
            }
            json!({ "role": msg.role, "content": blocks })
        })
        .collect();
    Value::Array(out)
}

fn encode_block(block: &ContentBlock) -> Value {
    match block {
        ContentBlock::Text { text } => json!({ "type": "text", "text": text }),
        ContentBlock::Thinking { thinking } => json!({ "type": "thinking", "thinking": thinking }),
        ContentBlock::ToolUse { id, name, input } => {
            json!({ "type": "tool_use", "id": id, "name": name, "input": input })
        }
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => json!({
            "type": "tool_result",
            "tool_use_id": tool_use_id,
            "content": content,
            "is_error": is_error,
        }),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::build_request_body;
    use crate::provider::ChatRequest;
    use crate::tools::ToolDefinition;
    use crate::types::{ContentBlock, Message, ReasoningEffort, Role};

    #[test]
    fn request_body_sets_cache_breakpoints_and_thinking_budget() {
        let req = ChatRequest {
            system: "sys".to_string(),
            messages: vec![
                Message::user_text("first"),
                Message {
                    role: Role::Assistant,
                    content: vec![ContentBlock::Text { text: "ok".into() }],
                },
                Message::user_text("second"),
            ],
            tools: vec![
                ToolDefinition {
                    name: "a",
                    description: "da",
                    input_schema: json!({ "type": "object" }),
                },
                ToolDefinition {
                    name: "b",
                    description: "db",
                    input_schema: json!({ "type": "object" }),
                },
            ],
            reasoning: ReasoningEffort::Medium,
            max_tokens: 1024,
        };
        let body = build_request_body("claude-sonnet-4-6", &req);
        assert_eq!(body["max_tokens"], 8193);
        assert_eq!(body["thinking"]["budget_tokens"], 8192);
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
        assert!(body["tools"][0].get("cache_control").is_none());
        assert_eq!(body["tools"][1]["cache_control"]["type"], "ephemeral");
        assert_eq!(
            body["messages"][0]["content"][0]["cache_control"]["type"],
            "ephemeral"
        );
        assert!(
            body["messages"][2]["content"][0]
                .get("cache_control")
                .is_none()
        );
    }

    #[test]
    fn reasoning_off_omits_thinking_field() {
        let req = ChatRequest {
            system: String::new(),
            messages: vec![Message::user_text("hi")],
            tools: vec![],
            reasoning: ReasoningEffort::Off,
            max_tokens: 256,
        };
        let body = build_request_body("claude-sonnet-4-6", &req);
        assert_eq!(body["max_tokens"], 256);
        assert!(body.get("thinking").is_none());
        assert!(body.get("system").is_none());
        assert!(body.get("tools").is_none());
    }
}
