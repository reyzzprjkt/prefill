# Module 4 Guide: `engine` (plus `session` & `metrics`)

`engine` is the brain of `ruy v2`. It connects `providers` (the LLM) and `tools` (the 6 workspace tools) inside a clean, decoupled state machine that works identically for both headless CLI runs and the future Phase 2 TUI.

In `ruy v0.3`, `engine.rs` had grown into a 3,245-line monolith. In `ruy v2`, it is split into 10 focused files — every single file ≤ 291 lines!

## File Map

| File | Lines | Job |
| --- | --- | --- |
| `crates/ruy/src/engine/mod.rs` | 291 | `AgentEngine` + `EngineConfig` + `run_prompt()` (headless) & `run_loop()` (TUI channel loop). |
| `crates/ruy/src/engine/turn.rs` | 279 | Per-turn helpers: live stream forwarding with `ttft_ms` + cancel, approval waiting, tool batching & doom-loop hook. |
| `crates/ruy/src/engine/state.rs` | 65 | Explicit `AgentState`, `UserCommand`, `AgentEvent`, and `RunSummary` types. |
| `crates/ruy/src/engine/prompt.rs` | 38 | Ultra-compact opinionated system prompt (≤ 1,000 bytes; combined with all 6 tool schemas ≤ 2,800 bytes / ~700 tokens). |
| `crates/ruy/src/engine/permissions.rs` | 290 | Classifies every tool call as `ReadOnly`, `Write`, or `Destructive` and decides whether `Interactive` mode must ask first. |
| `crates/ruy/src/engine/budget.rs` | 165 | `TurnBudget` (`max_turns`) and `LoopDetector` (redirects at 3 identical tool errors, aborts at 5). |
| `crates/ruy/src/engine/compaction.rs` | 279 | Two-stage deterministic context compaction (instant, zero extra LLM tokens) preserving `ToolUse` ↔ `ToolResult` pairing. |
| `crates/ruy/src/engine/tests.rs` | 247 | 4 offline end-to-end tests driving `AgentEngine` with `MockProvider` + real `ToolRunner` on `tempfile` dirs. |
| `crates/ruy/src/session.rs` | 164 | Append-only JSONL `SessionStore` (`Header`, `Message`, `Metrics`) with per-record `flush()` and `load()`. |
| `crates/ruy/src/metrics.rs` | 130 | `TurnMetrics` & `RunMetrics` (`turns`, `total_usage`, `cache_hit_ratio`, `tool_error_rate`, `ttft_ms`, `duration_ms`). |

## How One Agent Run Flows

```text
User prompt ──► push_message(User) ──► SessionStore (JSONL)
                     │
                     ▼  (repeat up to max_turns)
          1. compact_if_needed()   ──► Stage 1: prune stale >2KiB tool outputs
                     │                 Stage 2: fold oldest middle turns (keeps prompt + last 6)
                     ▼
          2. stream_turn()         ──► Provider::stream_chat() + tokio::select! on Cancel
                     │                 forwards TextDelta / ThinkingDelta + records ttft_ms
                     ▼
          3. No ToolUse blocks?    ──► YES: record TurnMetrics, emit Done(RunSummary), return!
                     │ NO
                     ▼
          4. resolve_and_run_tools()
             ├── Interactive mode? Pause on Write/Destructive until Approve/Deny/Cancel
             ├── Approved calls run via ToolRunner::execute_batch (parallel reads / serial writes)
             ├── Denied/cancelled calls emit paired ToolResult { is_error: true } (Invariant #1!)
             └── LoopDetector checks repeated errors (3x → Redirect hint, 5x → Abort)
                     │
                     ▼
          5. push_message(User [ToolResult...]) ──► next turn!
```

## Key Design Decisions

1. **Core Invariant #1 (`ToolUse` ↔ `ToolResult` pairing):**
   Anthropic and OpenAI APIs return HTTP 400 if an assistant message contains a `ToolUse` without a matching `ToolResult` in the very next user message. Even when a user denies a tool or cancels mid-batch, `turn.rs` emits a matching `ToolResult { is_error: true }` for every `ToolUse` ID so history stays valid.
2. **Prefix-preserving two-stage compaction:**
   `system_prompt` and `tool_defs` are created once in `AgentEngine::new` and never mutated mid-session, keeping Anthropic prompt caching hot. When history crosses 80% of the context limit, Stage 1 prunes old large tool outputs first; Stage 2 only folds old middle turns at a safe boundary that never separates a `ToolUse` from its `ToolResult`.
3. **Word-boundary permission checks:**
   In `permissions.rs`, checking `"dd "` naively would falsely flag `"add "` as destructive, and checking `"ls"` naively would treat `"lsblk"` as read-only. Boundary-aware matching avoids both false positives and bypasses (like `ls && rm -rf /`).

## Key Rust Concepts Used Here

- **`tokio::select!` in `turn.rs`:** Races two async futures concurrently — receiving the next `StreamEvent` from the provider vs. receiving `UserCommand::Cancel` from the user — so pressing Cancel aborts a streaming response immediately.
- **Rust 2024 `if let ... && let ...` chains:** Seen in `push_message`: `if let Some(store) = &self.session && let Err(err) = store.append(...)` lets you combine two pattern matches cleanly without extra nesting!
- **`std::collections::hash_map::DefaultHasher`:** Used by `LoopDetector` to hash `(tool_name, args_json, error_prefix)` into a `u64` signature using only the Rust standard library (zero extra crates).
- **Decoupled `#[cfg(test)] mod tests;`:** Putting `#[cfg(test)] mod tests;` at the bottom of `engine/mod.rs` tells Rust to load the large integration tests from `crates/ruy/src/engine/tests.rs` only during `cargo test`, keeping `engine/mod.rs` clean and under 300 lines.
