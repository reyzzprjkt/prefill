# Spec: providers — V1

Traces to capability map module: `providers` (`spec/capability-map.md`)
Depends on: `core-types`, `tools` (for `ToolDefinition`)

## Objective

Build the LLM streaming provider layer for `ruy v2` supporting:
1. **Anthropic native `/v1/messages`** with SSE streaming, extended thinking (`ReasoningEffort`), and prompt-cache breakpoints (`cache_control: { "type": "ephemeral" }`).
2. **OpenAI-compatible `/v1/chat/completions`** covering OpenAI, OpenRouter, DeepSeek, Ollama, and custom `--base-url` endpoints with SSE streaming and streamed tool-call delta reassembly.
3. **Resilient retries & clean failure handling:** Exponential backoff on HTTP `429` / `5xx` (honoring `Retry-After`), fail-fast on `4xx` auth/bad-request errors, and discarding incomplete tool-call JSON on mid-stream disconnect.
4. **Zero-network `MockProvider`** (under `#[cfg(test)]`) so `engine` and `providers` tests run deterministically in milliseconds without hitting live APIs.

## Tech Stack

- Rust `edition = "2024"` inside binary crate `crates/ruy`
- Existing deps: `serde`, `serde_json`, `thiserror`, `tokio`
- New runtime dep:
  - `reqwest` (`version = "0.12"`, `default-features = false`, `features = ["rustls-tls", "json"]`) — pure-Rust TLS (no OpenSSL dependency) and built-in `Response::chunk().await` streaming (no `futures-util` crate needed).

## Commands

- Fast check (after every slice): `./scripts/check.sh fast`
- Milestone check (release build + binary size): `./scripts/check.sh milestone`
- Provider unit tests: `cargo test -p ruy provider::`

## Project Structure

Every `.rs` file in `crates/ruy/src/provider/` MUST stay ≤ 350 lines:

```text
crates/ruy/src/provider/
├── mod.rs        # Provider enum, ChatRequest/ChatResponse, StreamEvent, StopReason, retry/backoff helper
├── sse.rs        # Incremental UTF-8-safe SSE frame parser (handles arbitrary TCP chunk splits)
├── anthropic.rs  # Anthropic /v1/messages request builder (with cache breakpoints) + SSE decoder
├── openai.rs     # OpenAI-compat /v1/chat/completions request builder + SSE tool-call reassembler
└── mock.rs       # Scripted MockProvider (#[cfg(test)]) for deterministic engine/provider tests
```

Small supporting additions in existing files:
- `crates/ruy/src/config.rs`: add `pub fn expose(&self) -> &str` on `SecretString` (still redacted in `Debug`).
- `crates/ruy/src/error.rs`: add `RuyError::Provider(String)` variant.

## Core Types & Code Style

Closed `enum` dispatch (zero `dyn LlmProvider`, zero `async-trait`, zero `.unwrap()`/`.expect()` outside tests):

```rust
#[derive(Debug, Clone)]
pub enum Provider {
    Anthropic(AnthropicProvider),
    OpenAiCompat(OpenAiCompatProvider),
    #[cfg(test)]
    Mock(MockProvider),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    TextDelta(String),
    ThinkingDelta(String),
    ToolCallStart { id: String, name: String },
    Usage(TokenUsage),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatResponse {
    pub message: Message,
    pub usage: TokenUsage,
    pub stop_reason: StopReason,
}
```

`Provider::stream_chat(&self, req: &ChatRequest, tx: &mpsc::Sender<StreamEvent>) -> Result<ChatResponse, RuyError>` emits live deltas over `tx` and returns the finalized `ChatResponse` once the stream finishes cleanly.

## Retry & Failure Handling

- Retryable: HTTP `429`, HTTP `500..=599`, and pre-header connection/timeout errors — max **3 retries** with exponential backoff (`500ms`, `1s`, `2s`), honoring numeric `Retry-After` headers (capped at `30s`).
- Non-retryable: HTTP `400`, `401`, `403`, `404` — fail immediately with `RuyError::Provider` containing status code + concise body snippet (never logging API keys).
- Mid-stream disconnect (EOF before `message_stop` / `[DONE]`): discard any incomplete tool-call JSON and return `Err(RuyError::Provider("stream ended unexpectedly..."))` so partial JSON is never executed.

## Testing Strategy

- All unit tests live in `#[cfg(test)] mod tests` inside each file under `crates/ruy/src/provider/`.
- `sse.rs`: tests split UTF-8 chunks, `\r\n` vs `\n`, multi-line `data:` frames, comments, and `[DONE]`.
- `anthropic.rs`: tests request JSON (including `cache_control` breakpoints and `thinking` budgets) and SSE decoding of text + thinking + multi-chunk `input_json_delta` tool calls + cache usage metrics + truncated-stream error.
- `openai.rs`: tests request JSON (tool result role mapping, `stream_options`) and SSE decoding of text + interleaved multi-index `tool_calls` delta reassembly + usage + truncated-stream error.
- `mod.rs`: tests retry/backoff calculation (`Retry-After` parsing & cap) and `MockProvider` streaming.

## Boundaries

- **Always:** Enforce `CONSTRAINTS.md` (≤ 350 lines/file, zero `.unwrap()`/`.expect()` outside tests, zero clippy warnings, `cargo fmt` clean). Never include `SecretString` values in error messages or logs.
- **Ask first:** Adding any dependency beyond `reqwest` (`rustls-tls`, `json`); adding new provider protocols beyond Anthropic native and OpenAI-compatible.
- **Never:** Execute incomplete tool-call JSON from a dropped SSE stream; hit live external LLM APIs during `cargo test`.

## Success Criteria

1. `sse.rs` parses arbitrary chunked SSE byte streams (including multi-byte UTF-8 split across chunks) without panicking.
2. `anthropic.rs` emits valid `/v1/messages` payloads with `cache_control: { "type": "ephemeral" }` breakpoints and accurately decodes text, thinking, tool calls, and `TokenUsage` (including `cache_read` and `cache_write`).
3. `openai.rs` emits valid `/v1/chat/completions` payloads and accurately reassembles streamed `tool_calls` deltas across multiple chunks and indices.
4. Both providers reject mid-stream EOF without executing partial tool JSON, and `retry_delay` honors `Retry-After` with a 30s cap.
5. `MockProvider` replays scripted `StreamEvent`s + `ChatResponse`s for downstream `engine` tests.
6. `./scripts/check.sh milestone` passes with 100% green tests and release binary size stays well below the 6.5 MiB limit (checking the `reqwest` + `rustls` size impact explicitly).

## Out of Scope (Deferred)

- Anthropic OAuth / Bedrock / Vertex auth flows — V2 backlog (V1 uses standard API key auth).
- OpenAI Responses API (`/v1/responses`) — V2 backlog (V1 uses `/v1/chat/completions` for maximum compatibility across OpenAI, OpenRouter, DeepSeek, Ollama).
- Live model-list discovery (`/v1/models`) — deferred until Phase 2 TUI model picker.

## Open Questions

1. Are you good with adding `reqwest` (`0.12`, `default-features = false`, `features = ["rustls-tls", "json"]`) as our HTTP/SSE client?
2. Earlier we noticed your `~/.config/ruy/.env` had `RUY_PROVIDER=opencode-go` — should we keep the 5 presets (`anthropic`, `openrouter`, `deepseek`, `openai`, `ollama`) for now, or also add `opencode-go` as a preset in `config.rs` (if so, what base URL & env var)?
