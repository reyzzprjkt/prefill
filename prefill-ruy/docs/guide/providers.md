# Module 3 Guide: `providers`

`providers` is how `ruy v2` talks to LLMs over HTTPS using Server-Sent Events (SSE) streaming. It supports both **Anthropic native (`/v1/messages`)** and **OpenAI-compatible (`/v1/chat/completions`)** endpoints — plus an offline `MockProvider` for fast unit tests.

## File Map

| File | Lines | Job |
| --- | --- | --- |
| `crates/ruy/src/provider/mod.rs` | 292 | Closed `enum Provider`, `ChatRequest`/`ChatResponse`/`StreamEvent`, and HTTP retry/backoff helper. |
| `crates/ruy/src/provider/sse.rs` | 161 | Incremental raw-byte SSE frame parser (UTF-8-safe even when an emoji splits across TCP chunks). |
| `crates/ruy/src/provider/anthropic.rs` | 240 | Builds Anthropic `/v1/messages` JSON (with prompt-cache breakpoints & thinking budgets) and runs the HTTP stream. |
| `crates/ruy/src/provider/anthropic_stream.rs` | 334 | Pure state machine turning Anthropic SSE frames into `StreamEvent`s + final `ChatResponse`. |
| `crates/ruy/src/provider/openai.rs` | 223 | Builds OpenAI-compatible `/v1/chat/completions` JSON (tool-call & tool-result role mapping) and runs the HTTP stream. |
| `crates/ruy/src/provider/openai_stream.rs` | 271 | Pure state machine decoding OpenAI SSE deltas and reassembling multi-chunk `tool_calls` JSON. |
| `crates/ruy/src/provider/mock.rs` | 41 | `#[cfg(test)]` scripted `MockProvider` so `engine` tests run in milliseconds without network calls. |

## How a Streaming Turn Works

```text
ChatRequest (system + messages + 6 tools + reasoning)
        │
        ▼
Provider::stream_chat(&req, &tx)
        ├── send_with_retry() ──► retries HTTP 429 / 5xx up to 3x (honors Retry-After ≤ 30s)
        │                         fails fast on HTTP 400 / 401 / 403 / 404
        ▼
while let Some(chunk) = resp.chunk().await?
        │
        ▼
SseParser::push(&chunk) ──► complete SseEvents (event + data)
        │
        ▼
AnthropicStreamDecoder / OpenAiStreamDecoder
        ├── emits live StreamEvent::TextDelta / ThinkingDelta / ToolCallStart over `tx`
        └── on clean stop (`message_stop` / `[DONE]`) returns `ChatResponse { message, usage, stop_reason }`
            (if stream drops early, discards partial tool JSON and returns `Err`)
```

## Key Design Decisions

1. **Why closed `enum Provider` instead of `Box<dyn LlmProvider>`?**
   We only ever support two wire protocols (`Anthropic` and `OpenAiCompat`) plus `Mock` in tests. A closed `enum` avoids Rust's `dyn` + `async fn` vtable complexity (`async-trait`), compiles faster, and is much easier to read.
2. **Anthropic prompt caching (`cache_control: { "type": "ephemeral" }`):**
   `anthropic.rs` automatically places cache breakpoints on the system prompt, the last tool schema, and the last content block of the penultimate user turn. Because `ruy` keeps its prefix stable across turns, most input tokens are served as cheap, fast `cache_read` tokens.
3. **OpenAI `cached_tokens` normalization:**
   OpenAI reports `cached_tokens` as a *subset* of `prompt_tokens`, whereas Anthropic reports `input_tokens` and `cache_read_input_tokens` separately. `openai_stream.rs` subtracts `cached_tokens` from `prompt_tokens` so `TokenUsage::total()` and `cache_hit_ratio()` mean the exact same thing across every provider.
4. **Never executing truncated tool JSON:**
   If a network glitch cuts an SSE stream off halfway through a `write_file` argument, both decoders reject the incomplete turn on `finish()` instead of handing broken JSON to `tools`.

## Key Rust Concepts Used Here

- **Raw byte buffering in `SseParser`:** TCP packets can split a 4-byte emoji (`🚀`) in half. Instead of converting each chunk directly to a `String`, `SseParser` appends bytes into `Vec<u8>` and only decodes a line once it sees ASCII `\n` (which never appears inside a multi-byte UTF-8 sequence!).
- **`std::mem::take(&mut self.data_lines)`:** Moves the `Vec<String>` out of `self` and leaves an empty `Vec::new()` behind in one zero-allocation step.
- **Generic closure `F: Fn() -> reqwest::RequestBuilder`:** In `send_with_retry`, `reqwest::RequestBuilder` is consumed by `.send()`. Passing a closure lets us rebuild a fresh request on each retry attempt cleanly.
- **`tokio::sync::mpsc::Sender<StreamEvent>`:** A bounded multi-producer, single-consumer async channel. Providers push live text/thinking deltas into `tx` while the caller (headless CLI or future TUI) renders them in real time.
