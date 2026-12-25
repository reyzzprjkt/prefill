# Low-Level Design (LLD)

## Module Layout (`crates/ruy/src/`)

Each module has one clear job and an enforced cap of ≤ 350 lines per file (no monolithic `engine.rs`).

```text
crates/ruy/src/
├── main.rs              # CLI arg parsing, mode dispatch (headless vs tui)
├── config.rs            # Env / ~/.config/ruy/.env loading, provider presets
├── types.rs             # Core domain types: Message, ContentBlock, ToolCall, TokenUsage
├── provider/
│   ├── mod.rs           # Provider enum (Anthropic | OpenAiCompat | Mock) + StreamEvent + retry/backoff
│   ├── sse.rs           # Incremental UTF-8-safe SSE frame parser
│   ├── anthropic.rs     # Native /v1/messages request builder (cache breakpoints) + HTTP streaming
│   ├── anthropic_stream.rs # Pure Anthropic SSE state-machine decoder
│   ├── openai.rs        # OpenAI-compatible /v1/chat/completions request builder + HTTP streaming
│   ├── openai_stream.rs # Pure OpenAI SSE decoder & tool-call delta reassembler
│   └── mock.rs          # Scripted MockProvider (#[cfg(test)])
├── tools/
│   ├── mod.rs           # ToolRunner + compact JSON schemas + parallel read / serial write batching
│   ├── sandbox.rs       # Workspace path canonicalization & symlink-escape enforcement
│   ├── truncate.rs      # UTF-8-safe head+tail output truncation with byte/line counts
│   ├── files.rs         # read_file (line-numbered, binary sniff) & write_file (atomic)
│   ├── edit.rs          # edit_file (exact/trimmed match + nearby-line mismatch hints)
│   ├── search.rs        # search (rg subprocess with pure-Rust fallback) & list_dir
│   └── bash.rs          # Shell execution, bounded pipe readers, timeout, Unix killpg
├── engine/
│   ├── mod.rs           # AgentEngine + EngineConfig + run_prompt() / run_loop()
│   ├── turn.rs          # Stream forwarding (ttft_ms + Cancel), approvals, tool batching
│   ├── state.rs         # Explicit AgentState, UserCommand, AgentEvent, RunSummary
│   ├── prompt.rs        # Ultra-compact system prompt (≤ 1,000B; Turn-1 overhead ≤ 700 tokens)
│   ├── compaction.rs    # Two-stage deterministic prefix-preserving compaction
│   ├── budget.rs        # TurnBudget & LoopDetector (redirect 3x / abort 5x)
│   ├── permissions.rs   # Risk classifier (ReadOnly / Write / Destructive) & PermissionMode
│   └── tests.rs         # End-to-end offline tests (MockProvider + real ToolRunner)
├── session.rs           # Append-only JSONL session log & resume
├── metrics.rs           # Turn/run telemetry (TTFT, tokens, cache hit %, tool errors)
├── headless.rs          # Phase 1: --prompt, --json, --session, SIGINT/SIGTERM telemetry flush
├── headless_tests.rs    # Offline headless plain + JSON tests (MockProvider + tempfile)
└── tui/
    ├── mod.rs           # TerminalGuard (RAII) + Tokio/crossterm event loop wired to AgentEngine::run_loop
    ├── app.rs           # Pure AppState, handle_key, slash commands, prompt history, scroll
    ├── app_events.rs    # AppState::handle_agent_event (streaming buffers, tool cards, live metrics)
    ├── app_tests.rs     # Offline TUI state & keybinding unit tests
    ├── markdown.rs      # Lightweight zero-dep Markdown -> ratatui Lines renderer
    └── render.rs        # Full-screen ratatui layout + TestBackend render tests
```

## Agent State Machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Streaming: UserCommand::Prompt
    Streaming --> AwaitingApproval: ToolCall needs confirmation (interactive)
    Streaming --> RunningTools: ToolCalls auto-approved
    Streaming --> Idle: Final text response (no tool calls)
    AwaitingApproval --> RunningTools: Approved
    AwaitingApproval --> Streaming: Denied (inject denial ToolResult)
    RunningTools --> Compacting: Context exceeds threshold
    RunningTools --> Streaming: ToolResults appended
    Compacting --> Streaming: History compacted
    Streaming --> Failed: Unrecoverable API / budget error
    RunningTools --> Idle: UserCommand::Cancel
    Failed --> Idle: Reset / Exit
```

## Core Invariants ("Must Always Hold")
1. **Valid message alternation:** Every `ToolCall` emitted by the assistant has a matching `ToolResult` with the same `id` before the next LLM request (even on cancellation or error).
2. **Prompt-cache prefix stability:** The system prompt, tool definitions, and already-sent history prefix are never mutated mid-session unless compaction explicitly triggers.
3. **Bounded tool output:** No single tool result can blow up context; large outputs are truncated with head+tail preservation and byte/line counts.
4. **No orphan processes:** Cancelling a turn or timing out `bash` kills the entire child process group, not just the parent shell PID.
5. **Zero-panic runtime:** Library/domain code returns `Result<T, RuyError>` — no `.unwrap()` / `.expect()` on untrusted model output, JSON, or I/O.

## Primary Testing Seams
- `Provider` is an `enum` with a `Mock(MockProvider)` variant in `#[cfg(test)]` — zero network needed to test streaming, tool reassembly, retries, and loop breaking.
- `tools::sandbox` and `tools::files` test against temporary directories (`tempfile`).
- `engine::compaction` and `engine::budget` are pure functions over `Vec<Message>` and counters.
