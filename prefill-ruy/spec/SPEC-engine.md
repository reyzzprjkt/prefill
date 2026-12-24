# Spec: engine — V1

Traces to capability map module: `engine` (`spec/capability-map.md`)
Depends on: `core-types`, `providers`, `tools`

## Objective

Build the core agent execution engine for `ruy v2`: an explicit state machine, bounded `mpsc` event/command loop, risk-classified permission gate, turn/doom-loop budget guard, two-stage prefix-preserving context compaction, ultra-compact system prompt, append-only JSONL session log, and run/turn metrics.

This module connects `providers` + `tools` into a complete, testable coding-agent loop (exercised end-to-end offline via `MockProvider` + `tempfile` workspaces) while honoring `CONSTRAINTS.md`:
- **Turn-1 overhead ≤ 900 tokens:** System prompt (~200–250 tokens) + 6 compact tool schemas (~420 tokens) ≈ 650 tokens total.
- **Zero monoliths:** Every `.rs` file stays ≤ 350 lines (replacing v0.3's 3,245-line `engine.rs`).
- **Valid message alternation invariant:** Every `ToolUse` emitted by the assistant always receives a matching `ToolResult` with the same `tool_use_id` (including on denial or error).

## Tech Stack

- Rust `edition = "2024"` inside binary crate `crates/ruy`
- **Zero new external dependencies** — uses only `std`, `serde`, `serde_json`, `tokio`, and internal modules (`types`, `tools`, `provider`).

## Commands

- Fast check (after every slice): `./scripts/check.sh fast`
- Milestone check (release build + binary size): `./scripts/check.sh milestone`
- Engine/session/metrics tests: `cargo test -p ruy engine::` / `cargo test -p ruy session::` / `cargo test -p ruy metrics::`

## Project Structure

Every `.rs` file MUST stay ≤ 350 lines:

```text
crates/ruy/src/
├── session.rs               # Append-only JSONL session writer & loader (SessionStore)
├── metrics.rs               # RunMetrics & TurnMetrics (tokens, cache hit %, tool error %, TTFT, duration)
└── engine/
    ├── mod.rs               # AgentEngine, EngineConfig, run_prompt() + command-channel run_loop()
    ├── state.rs             # AgentState, UserCommand, AgentEvent, RunSummary
    ├── prompt.rs            # Ultra-compact opinionated coding-agent system prompt (≤ 1,000 chars)
    ├── permissions.rs       # RiskLevel (ReadOnly / Write / Destructive) & PermissionMode classifier
    ├── budget.rs            # TurnBudget & LoopDetector (doom-loop redirect at 3x, abort at 5x)
    └── compaction.rs        # Two-stage prefix-preserving context compaction (prune stale outputs, then fold)
```

## Core Contracts & Code Style

- **State & Events (`engine/state.rs`):**
  - `AgentState`: `Idle | Streaming | AwaitingApproval | RunningTools | Compacting | Failed`
  - `UserCommand`: `Prompt(String) | Approve { tool_use_id: String } | Deny { tool_use_id: String, reason: Option<String> } | Cancel`
  - `AgentEvent`: `StateChanged(AgentState) | TextDelta(String) | ThinkingDelta(String) | ToolStart { id, name } | ApprovalRequired { id, name, risk, preview } | ToolFinished(ToolOutput) | TurnFinished(TurnMetrics) | Compacted { before_tokens, after_tokens } | Error(String) | Done(RunSummary)`
- **Permission Classification (`engine/permissions.rs`):**
  - `ReadOnly`: `read_file`, `search`, `list_dir`, plus safe read-only `bash` commands (`ls`, `cat`, `pwd`, `echo`, `git status`, `git diff`, `git log`, `rg`).
  - `Destructive`: `bash` commands containing high-risk patterns (`rm -rf`, `git reset --hard`, `git push --force`, `sudo `, `mkfs`, `dd `, `| sh`, `| bash`).
  - `Write`: `write_file`, `edit_file`, and all other `bash` commands.
  - `PermissionMode::AutoApprove` (used in headless/evals) runs all tools without pausing; `PermissionMode::Interactive` (used in Phase 2 TUI) pauses on `Write`/`Destructive` and awaits `UserCommand::Approve`/`Deny`.
- **Doom-Loop Guard (`engine/budget.rs`):**
  - Hashes `(tool_name, args_json, error_prefix)` on each failing tool output.
  - 3 identical failures → `LoopAction::Redirect` (appends firm redirect instruction to `ToolResult` so the model changes strategy).
  - 5 identical failures → `LoopAction::Abort` (stops turn cleanly to prevent runaway token burn).
- **Prefix-Preserving Compaction (`engine/compaction.rs`):**
  - Stage 1: Replaces stale large `ToolResult` contents (> 2,000 bytes) in older messages (leaving the newest 6 messages untouched) with `[pruned tool output: N bytes]`.
  - Stage 2: If still above threshold (default 80% of 160,000-token window), folds oldest middle turns into a compact summary message while preserving the initial user prompt, newest 6 messages, and strict `ToolUse` ↔ `ToolResult` pairing.

## Testing Strategy

- All tests live in `#[cfg(test)] mod tests` in each file — 100% offline using `MockProvider` and `tempfile::tempdir()`.
- `permissions.rs`: tests `ReadOnly`, `Write`, and `Destructive` classification across file tools and bash commands.
- `budget.rs`: tests `max_turns` enforcement, `LoopDetector` redirect at 3x, abort at 5x, and reset on success.
- `compaction.rs`: tests Stage 1 stale-tool-output pruning, Stage 2 history folding, and invariant preservation (`ToolUse` ↔ `ToolResult` pairing never broken).
- `session.rs` & `metrics.rs`: tests JSONL append + reload round-trip, `tool_error_rate()`, and `cache_hit_ratio()`.
- `engine/mod.rs`: end-to-end multi-turn tests with `MockProvider` + real `ToolRunner` on a `tempdir`:
  1. Multi-turn `read_file` → `edit_file` → final answer flow verifying real file edit on disk + accurate `RunMetrics` + JSONL session log.
  2. Interactive denial test verifying denied tool injects a matching `ToolResult { is_error: true }` instead of running the tool.
  3. Doom-loop abort test verifying repeated failing tool calls trigger redirect and then abort cleanly.

## Boundaries

- **Always:** Enforce `CONSTRAINTS.md` (≤ 350 lines/file, zero `.unwrap()`/`.expect()` outside tests, zero clippy warnings, `cargo fmt` clean). Preserve `ToolUse` ↔ `ToolResult` pairing on every path.
- **Ask first:** Adding any new crate dependency (V1 needs zero); changing `AgentEvent`/`UserCommand` variants after Phase 2 TUI starts depending on them.
- **Never:** Mutate the system prompt or tool schema prefix mid-session (would invalidate prompt caching); execute a denied tool call; silently swallow errors without updating `RunMetrics`.

## Success Criteria

1. `prompt.rs` + `tool_definitions()` combined stay ≤ 2,800 bytes (~700 tokens, comfortably under the 900-token Turn-1 cap).
2. `permissions.rs`, `budget.rs`, `compaction.rs`, `session.rs`, and `metrics.rs` all pass isolated unit tests.
3. `engine/mod.rs` passes end-to-end multi-turn `MockProvider` + real `ToolRunner` tests (file edit, interactive denial, doom-loop abort, max-turns stop).
4. `./scripts/check.sh milestone` passes with 100% green tests and every `.rs` file ≤ 350 lines.

## Out of Scope (Deferred)

- Wiring `engine` into `main.rs` CLI flags (`--prompt`, `--json`, `SIGTERM` handler) — owned by Module 5 (`headless-cli`).
- LLM-generated summarization during Stage 2 compaction — V2 optimization if deterministic Stage 1+2 folding ever underperforms on long SWE-bench tasks.
- Session `/rewind` & `/replay` — explicitly out of scope per `docs/intent/ruy-v2.md`.

## Open Questions

1. Does this 2-stage deterministic compaction (Stage 1 prune stale tool outputs > 2 KiB, Stage 2 fold oldest middle turns without an extra LLM call) work for V1, so compaction is instant and costs 0 extra tokens? (Recommended: Yes — keeps latency & token usage lowest.)
