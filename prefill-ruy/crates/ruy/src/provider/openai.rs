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
        }
    }

    pub async fn stream_chat(
        &self,
        req: &ChatRequest,
        tx: &mpsc::Sender<StreamEvent>,
    ) -> Result<ChatResponse, RuyError> {
        let url = format!("{}/chat/completions", sanitize_base_url(&self.base_url));
        let body = build_request_body(&self.model, req);
        let mut resp = send_with_retry(|| {
            self.client
                .post(&url)
                .bearer_auth(self.api_key.expose())
                .header("content-type", "application/json")
                .json(&body)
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
            let mut tool_calls = Vec::new();
            for block in &msg.content {
                match block {
                    ContentBlock::Text { text } => texts.push(text.as_str()),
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
                    ContentBlock::Thinking { .. } | ContentBlock::ToolResult { .. } => {}
                }
            }
            let content = if texts.is_empty() && !tool_calls.is_empty() {
                Value::Null
            } else {
                Value::String(texts.join("\n"))
            };
            let mut obj = json!({ "role": "assistant", "content": content });
            if !tool_calls.is_empty()
                && let Some(map) = obj.as_object_mut()
            {
                map.insert("tool_calls".to_string(), Value::Array(tool_calls));
            }
            out.push(obj);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::build_request_body;
    use crate::provider::ChatRequest;
    use crate::types::{ContentBlock, Message, ReasoningEffort, Role};

    #[test]
    fn request_body_maps_tool_calls_results_and_stream_options() {
        let req = ChatRequest {
            system: "sys".to_string(),
            messages: vec![
                Message::user_text("read"),
                Message {
                    role: Role::Assistant,
                    content: vec![ContentBlock::ToolUse {
                        id: "c1".into(),
                        name: "read_file".into(),
                        input: json!({ "path": "a" }),
                    }],
                },
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: "c1".into(),
                        content: "hi".into(),
                        is_error: false,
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
            body["messages"][2]["tool_calls"][0]["function"]["name"],
            "read_file"
        );
        assert_eq!(body["messages"][3]["role"], "tool");
        assert_eq!(body["messages"][3]["tool_call_id"], "c1");
    }
}
