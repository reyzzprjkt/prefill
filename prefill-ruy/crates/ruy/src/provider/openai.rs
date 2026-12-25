use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::openai_stream::OpenAiStreamDecoder;
use super::sse::SseParser;
use super::{
    ChatRequest, ChatResponse, StreamEvent, emit_events, sanitize_base_url, send_with_retry,
};
use crate::config::SecretString;
use crate::error::RuyError;
use crate::types::{ContentBlock, Message, ReasoningEffort, Role};

/// OpenAI-compatible `/chat/completions` streaming provider.
#[derive(Debug, Clone)]
pub struct OpenAiCompatProvider {
    client: reqwest::Client,
    base_url: String,
    model: String,
    api_key: SecretString,
    session_id: String,
}

impl OpenAiCompatProvider {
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
            session_id: generate_session_id(),
        }
    }

    pub async fn stream_chat(
        &self,
        req: &ChatRequest,
        tx: &mpsc::Sender<StreamEvent>,
    ) -> Result<ChatResponse, RuyError> {
        let url = format!("{}/chat/completions", sanitize_base_url(&self.base_url));
        let body = build_request_body(&self.model, req);
        let is_opencode = is_opencode_url(&self.base_url);
        let mut resp = send_with_retry(|| {
            let builder = self
                .client
                .post(&url)
                .bearer_auth(self.api_key.expose())
                .header("content-type", "application/json");
            let builder = if is_opencode {
                builder.header("x-opencode-session", &self.session_id)
            } else {
                builder
            };
            builder.json(&body)
        })
        .await?;

        let mut parser = SseParser::new();
        let mut decoder = OpenAiStreamDecoder::new();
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

fn generate_session_id() -> String {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let pid = std::process::id();
    let counter = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("ruy-{unix_ms}-{pid}-{counter}")
}

fn is_opencode_url(base_url: &str) -> bool {
    base_url.to_ascii_lowercase().contains("opencode.ai")
}

pub(crate) fn build_request_body(model: &str, req: &ChatRequest) -> Value {
    let mut messages = Vec::new();
    if !req.system.is_empty() {
        messages.push(json!({ "role": "system", "content": req.system }));
    }
    for msg in &req.messages {
        encode_message(msg, &mut messages);
    }

    let mut body = json!({
        "model": model,
        "max_tokens": req.max_tokens,
        "stream": true,
        "stream_options": { "include_usage": true },
        "messages": messages,
    });
    if let Some(obj) = body.as_object_mut() {
        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.input_schema,
                        }
                    })
                })
                .collect();
            obj.insert("tools".to_string(), Value::Array(tools));
        }
        let effort = match req.reasoning {
            ReasoningEffort::Off => None,
            ReasoningEffort::Low => Some("low"),
            ReasoningEffort::Medium => Some("medium"),
            ReasoningEffort::High => Some("high"),
        };
        if let Some(val) = effort {
            obj.insert("reasoning_effort".to_string(), json!(val));
        }
    }
    body
}

fn encode_message(msg: &Message, out: &mut Vec<Value>) {
    match msg.role {
        Role::User => {
            let mut texts = Vec::new();
            for block in &msg.content {
                match block {
                    ContentBlock::ToolResult {
                        tool_use_id,
                        content,
                        ..
                    } => out.push(json!({
                        "role": "tool",
                        "tool_call_id": tool_use_id,
                        "content": content,
                    })),
                    ContentBlock::Text { text } => texts.push(text.as_str()),
                    _ => {}
                }
            }
            if !texts.is_empty() {
                out.push(json!({ "role": "user", "content": texts.join("\n\n") }));
            }
        }
        Role::Assistant => {
            let mut texts = Vec::new();
            let mut reasoning = Vec::new();
            let mut tool_calls = Vec::new();
            for block in &msg.content {
                match block {
                    ContentBlock::Text { text } => texts.push(text.as_str()),
                    ContentBlock::Thinking { thinking } => reasoning.push(thinking.as_str()),
                    ContentBlock::ToolUse { id, name, input } => {
                        tool_calls.push(json!({
                            "id": id,
                            "type": "function",
                            "function": {
                                "name": name,
                                "arguments": input.to_string(),
                            }
                        }));
                    }
                    ContentBlock::ToolResult { .. } => {}
                }
            }
            let content = if texts.is_empty() && !tool_calls.is_empty() {
                Value::Null
            } else {
                Value::String(texts.join("\n"))
            };
            let mut obj = json!({ "role": "assistant", "content": content });
            if let Some(map) = obj.as_object_mut() {
                if !reasoning.is_empty() {
                    map.insert(
                        "reasoning_content".to_string(),
                        Value::String(reasoning.join("\n")),
                    );
                }
                if !tool_calls.is_empty() {
                    map.insert("tool_calls".to_string(), Value::Array(tool_calls));
                }
            }
            out.push(obj);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{OpenAiCompatProvider, build_request_body, is_opencode_url};
    use crate::config::SecretString;
    use crate::provider::ChatRequest;
    use crate::types::{ContentBlock, Message, ReasoningEffort, Role};

    #[test]
    fn opencode_url_detection_and_distinct_session_ids() {
        assert!(is_opencode_url("https://opencode.ai/zen/go/v1"));
        assert!(is_opencode_url("https://OPENCODE.AI/zen/v1"));
        assert!(!is_opencode_url("https://api.openai.com/v1"));
        assert!(!is_opencode_url("https://ai-gateway.vercel.sh/v1"));

        let first = OpenAiCompatProvider::new(
            reqwest::Client::new(),
            "https://opencode.ai/zen/go/v1".to_string(),
            "m".to_string(),
            SecretString::new("k"),
        );
        let second = OpenAiCompatProvider::new(
            reqwest::Client::new(),
            "https://opencode.ai/zen/go/v1".to_string(),
            "m".to_string(),
            SecretString::new("k"),
        );
        assert!(first.session_id.starts_with("ruy-"));
        assert!(second.session_id.starts_with("ruy-"));
        assert_ne!(first.session_id, second.session_id);
    }

    #[test]
    fn request_body_maps_tool_calls_results_and_stream_options() {
        let req = ChatRequest {
            system: "sys".to_string(),
            messages: vec![
                Message::user_text("read"),
                Message {
                    role: Role::Assistant,
                    content: vec![
                        ContentBlock::Thinking {
                            thinking: "need to read a".into(),
                        },
                        ContentBlock::Thinking {
                            thinking: "call read_file".into(),
                        },
                        ContentBlock::ToolUse {
                            id: "c1".into(),
                            name: "read_file".into(),
                            input: json!({ "path": "a" }),
                        },
                    ],
                },
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: "c1".into(),
                        content: "hi".into(),
                        is_error: false,
                    }],
                },
                Message {
                    role: Role::Assistant,
                    content: vec![ContentBlock::Text {
                        text: "done".into(),
                    }],
                },
            ],
            tools: vec![],
            reasoning: ReasoningEffort::High,
            max_tokens: 512,
        };
        let body = build_request_body("gpt-4.1", &req);
        assert_eq!(body["stream_options"]["include_usage"], true);
        assert_eq!(body["reasoning_effort"], "high");
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][2]["role"], "assistant");
        assert_eq!(
            body["messages"][2]["reasoning_content"],
            "need to read a\ncall read_file"
        );
        assert_eq!(
            body["messages"][2]["tool_calls"][0]["function"]["name"],
            "read_file"
        );
        assert_eq!(body["messages"][3]["role"], "tool");
        assert_eq!(body["messages"][3]["tool_call_id"], "c1");
        assert!(body["messages"][4].get("reasoning_content").is_none());
    }
}
