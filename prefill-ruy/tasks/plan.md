# Implementation Plan: providers (ruy v2)

Source spec: `spec/SPEC-providers.md`
Status: **Completed** (52/52 tests passing, `./scripts/check.sh milestone` green)

## Task List

- [x] Task 1: Add `reqwest` dep, `SecretString::expose`, `RuyError::Provider`, and `provider/sse.rs`
- [x] Task 2: Implement Anthropic `/v1/messages` builder & SSE decoder (`provider/anthropic.rs`, `provider/anthropic_stream.rs`)
- [x] Task 3: Implement OpenAI-compat `/v1/chat/completions` builder & SSE decoder (`provider/openai.rs`, `provider/openai_stream.rs`)
- [x] Task 4: Implement `MockProvider` (`provider/mock.rs`) & `Provider` enum + retry/backoff (`provider/mod.rs`)
- [x] Checkpoint: `./scripts/check.sh milestone` passes (52/52 tests) + `docs/guide/providers.md` written
