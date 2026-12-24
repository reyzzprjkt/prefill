#![allow(dead_code)]

pub mod anthropic;
mod anthropic_stream;
#[cfg(test)]
pub mod mock;
pub mod openai;
mod openai_stream;
pub mod sse;

use std::time::Duration;

use reqwest::StatusCode;
use tokio::sync::mpsc;

use self::anthropic::AnthropicProvider;
#[cfg(test)]
use self::mock::MockProvider;
use self::openai::OpenAiCompatProvider;
use crate::config::{Config, ProviderKind};
use crate::error::RuyError;
use crate::tools::ToolDefinition;
use crate::types::{Message, ReasoningEffort, TokenUsage};

const MAX_RETRIES: usize = 3;
const MAX_RETRY_AFTER: Duration = Duration::from_secs(30);
const MAX_ERROR_BODY_CHARS: usize = 512;

/// Closed enum dispatch over supported LLM providers.
#[derive(Debug, Clone)]
pub enum Provider {
    Anthropic(AnthropicProvider),
    OpenAiCompat(OpenAiCompatProvider),
    #[cfg(test)]
    Mock(MockProvider),
}

/// Outbound chat completion request shared across providers.
#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub reasoning: ReasoningEffort,
    pub max_tokens: u32,
}

/// Incremental streaming events emitted live while waiting for `ChatResponse`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    TextDelta(String),
    ThinkingDelta(String),
    ToolCallStart { id: String, name: String },
    Usage(TokenUsage),
}

/// Normalized stop reason across Anthropic and OpenAI-compatible providers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StopReason {
    #[default]
    EndTurn,
    ToolUse,
    MaxTokens,
    Other,
}

/// Finalized assistant turn returned after a stream completes cleanly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatResponse {
    pub message: Message,
    pub usage: TokenUsage,
    pub stop_reason: StopReason,
}

impl Provider {
    pub fn from_config(config: &Config) -> Result<Self, RuyError> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map_err(|err| RuyError::Provider(format!("failed to build HTTP client: {err}")))?;

        Ok(match config.kind {
            ProviderKind::Anthropic => Self::Anthropic(AnthropicProvider::new(
                client,
                config.base_url.clone(),
                config.model.clone(),
                config.api_key.clone(),
            )),
            ProviderKind::OpenAiCompat => Self::OpenAiCompat(OpenAiCompatProvider::new(
                client,
                config.base_url.clone(),
                config.model.clone(),
                config.api_key.clone(),
            )),
        })
    }

    pub async fn stream_chat(
        &self,
        req: &ChatRequest,
        tx: &mpsc::Sender<StreamEvent>,
    ) -> Result<ChatResponse, RuyError> {
        match self {
            Self::Anthropic(p) => p.stream_chat(req, tx).await,
            Self::OpenAiCompat(p) => p.stream_chat(req, tx).await,
            #[cfg(test)]
            Self::Mock(p) => p.stream_chat(req, tx).await,
        }
    }
}

pub(crate) fn sanitize_base_url(base_url: &str) -> &str {
    base_url.trim_end_matches('/')
}

pub(crate) fn parse_tool_json(
    name: &str,
    id: &str,
    buf: &str,
) -> Result<serde_json::Value, RuyError> {
    if buf.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    serde_json::from_str(buf).map_err(|err| {
        RuyError::Provider(format!("malformed tool JSON for '{name}' ({id}): {err}"))
    })
}

pub(crate) fn str_at(val: &serde_json::Value, key: &str) -> String {
    val.get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string()
}

pub(crate) fn retry_delay(attempt: usize, retry_after_header: Option<&str>) -> Duration {
    if let Some(secs) = retry_after_header
        .map(str::trim)
        .and_then(|s| s.parse::<u64>().ok())
    {
        return Duration::from_secs(secs).min(MAX_RETRY_AFTER);
    }
    let shift = attempt.min(6) as u32;
    Duration::from_millis(500_u64.saturating_mul(1_u64 << shift))
}

fn is_retryable_status(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

fn truncate_snippet(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push('…');
    out
}

pub(crate) async fn send_with_retry<F>(build_req: F) -> Result<reqwest::Response, RuyError>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    for attempt in 0..=MAX_RETRIES {
        match build_req().send().await {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    return Ok(resp);
                }
                let retry_after = resp
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let body = resp.text().await.unwrap_or_default();
                let snippet = truncate_snippet(&body, MAX_ERROR_BODY_CHARS);
                if is_retryable_status(status) && attempt < MAX_RETRIES {
                    tokio::time::sleep(retry_delay(attempt, retry_after.as_deref())).await;
                    continue;
                }
                return Err(RuyError::Provider(format!("HTTP {status}: {snippet}")));
            }
            Err(err) => {
                if !err.is_builder() && attempt < MAX_RETRIES {
                    tokio::time::sleep(retry_delay(attempt, None)).await;
                    continue;
                }
                return Err(RuyError::Provider(format!("request failed: {err}")));
            }
        }
    }
    Err(RuyError::Provider(
        "request failed after retries".to_string(),
    ))
}

pub(crate) async fn emit_events(
    tx: &mpsc::Sender<StreamEvent>,
    events: Vec<StreamEvent>,
) -> Result<(), RuyError> {
    for ev in events {
        if tx.send(ev).await.is_err() {
            return Err(RuyError::Provider("stream consumer dropped".to_string()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::mpsc;

    use super::mock::MockProvider;
    use super::{ChatRequest, ChatResponse, Provider, StopReason, StreamEvent, retry_delay};
    use crate::config::{Config, ProviderKind, SecretString};
    use crate::types::{Message, ReasoningEffort, TokenUsage};

    #[test]
    fn retry_delay_uses_exponential_backoff_and_caps_retry_after() {
        assert_eq!(retry_delay(0, None), Duration::from_millis(500));
        assert_eq!(retry_delay(1, None), Duration::from_secs(1));
        assert_eq!(retry_delay(2, None), Duration::from_secs(2));
        assert_eq!(retry_delay(0, Some("7")), Duration::from_secs(7));
        assert_eq!(retry_delay(0, Some(" 120 ")), Duration::from_secs(30));
        assert_eq!(retry_delay(1, Some("invalid")), Duration::from_secs(1));
    }

    #[test]
    fn from_config_dispatches_anthropic_and_openai_compat() {
        let ant_cfg = Config {
            provider_name: "anthropic".to_string(),
            kind: ProviderKind::Anthropic,
            base_url: "https://api.anthropic.com".to_string(),
            model: "claude-sonnet-4-6".to_string(),
            api_key: SecretString::new("sk-ant-test"),
        };
        assert!(matches!(
            Provider::from_config(&ant_cfg),
            Ok(Provider::Anthropic(_))
        ));

        let oai_cfg = Config {
            provider_name: "openai".to_string(),
            kind: ProviderKind::OpenAiCompat,
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4.1".to_string(),
            api_key: SecretString::new("sk-oai-test"),
        };
        assert!(matches!(
            Provider::from_config(&oai_cfg),
            Ok(Provider::OpenAiCompat(_))
        ));
    }

    #[tokio::test]
    async fn mock_provider_emits_scripted_events_and_response() {
        let expected_resp = ChatResponse {
            message: Message::user_text("done"),
            usage: TokenUsage {
                input: 10,
                output: 5,
                cache_read: 0,
                cache_write: 0,
            },
            stop_reason: StopReason::EndTurn,
        };
        let provider = Provider::Mock(MockProvider::new(vec![Ok((
            vec![StreamEvent::TextDelta("done".to_string())],
            expected_resp.clone(),
        ))]));
        let req = ChatRequest {
            system: String::new(),
            messages: vec![Message::user_text("hi")],
            tools: vec![],
            reasoning: ReasoningEffort::Off,
            max_tokens: 128,
        };

        let (tx, mut rx) = mpsc::channel(8);
        let resp = provider.stream_chat(&req, &tx).await.unwrap();
        assert_eq!(resp, expected_resp);
        assert_eq!(
            rx.recv().await,
            Some(StreamEvent::TextDelta("done".to_string()))
        );
        assert!(provider.stream_chat(&req, &tx).await.is_err());
    }
}
