# Spec: tui — V1 (Phase 2 Full-Screen TUI)

Traces to capability map module: `tui` (`spec/capability-map.md`)
Depends on: `core-types`, `tools`, `providers`, `engine`

## Objective

Build the full-screen Claude Code / OpenCode-style interactive terminal UI for `ruy v2` on top of `AgentEngine`'s existing `UserCommand` / `AgentEvent` channels.

Running `ruy` with no `--prompt` flag launches the full-screen TUI with:
- Live streaming assistant responses, dimmed thinking indicator, and compact tool execution cards
- Interactive approval bar for `Write` / `Destructive` tool calls (`[y]` approve, `[n]` deny, `[Esc]` cancel)
- Live token, cache hit %, and turn/state status bar
- Lightweight Markdown rendering (code fences, inline code, bold, headings, bullets)
- Guaranteed terminal restoration via RAII `Drop` guard

## Tech Stack

- Rust `edition = "2024"` inside binary crate `crates/ruy`
- New runtime deps:
  - `ratatui` (`version = "0.29"`, `default-features = false`, `features = ["crossterm"]`)
  - `crossterm` (`version = "0.28"`)

## Commands

- Fast check: `./scripts/check.sh fast`
- Milestone check (full binary with TUI ≤ 6.5 MiB): `./scripts/check.sh milestone`
- TUI unit tests: `cargo test -p ruy tui::`
- Launch TUI: `cargo run -p ruy`

## Project Structure

Every `.rs` file in `crates/ruy/src/tui/` MUST stay ≤ 350 lines:

```text
crates/ruy/src/tui/
├── mod.rs       # TerminalGuard (RAII raw mode + alt screen), Tokio + crossterm event loop, wiring AgentEngine::run_loop
├── app.rs       # Pure AppState, FeedItem, PendingApproval, handle_agent_event(), handle_key(), slash commands (/help, /clear, /quit)
├── render.rs    # Full-screen ratatui layout: header bar, scrollable transcript, approval banner, input composer, status bar
└── markdown.rs  # Lightweight zero-dep Markdown -> ratatui Lines renderer (fenced code, inline code, bold, headings, lists)
```

Supporting edits:
- `crates/ruy/src/main.rs`: launch `tui::run_tui(&args, &config)` when `--prompt` is omitted (still keeping `--version` and `--help` strictly synchronous with zero Tokio / zero TUI startup!).
- `CONSTRAINTS.md`: remove Exception `E4` once `run_loop`, `PermissionMode::Interactive`, and `UserCommand::{Prompt,Approve,Deny}` are wired — leaving **zero** `dead_code` exceptions across the entire repo.

## Layout & Keybindings

```text
┌─ ruy 0.4.0-dev · anthropic/claude-sonnet-4-6 · reasoning: medium · prefill-ruy ───┐
│                                                                                    │
│  › Fix the off-by-one bug in truncate.rs                                           │
│                                                                                    │
│  ● read_file crates/ruy/src/tools/truncate.rs  ✓                                   │
│  Found the issue on line 14...                                                     │
│                                                                                    │
├─ [WRITE] Approve edit_file: crates/ruy/src/tools/truncate.rs?  [y] Yes [n] No ────┤
├─ › Type a prompt… (/help, /clear, /quit) ─────────────────────────────────────────┤
└─ Idle · 1.4k tok (82% cache) · 2 tools · Enter send · PgUp/Dn scroll · Ctrl+C quit┘
```

- `Enter`: submit prompt (when idle & input non-empty)
- `Alt+Enter` / `Shift+Enter`: insert newline in composer
- `y` / `n` (when `AwaitingApproval`): send `UserCommand::Approve` / `UserCommand::Deny`
- `Esc`: cancel active streaming/tool run (`UserCommand::Cancel`) or deny approval
- `PageUp` / `PageDown` (or `Ctrl+U` / `Ctrl+D`): scroll transcript
- `Up` / `Down` (when input is single-line): cycle prompt history
- `Ctrl+C`: cancel active turn if busy, or quit cleanly if idle

## Testing Strategy

- All tests live in `#[cfg(test)] mod tests` inside `tui/` — zero real TTY required:
  - `app.rs`: tests `handle_agent_event` (streaming text, tool start/finish, approval required, done metrics) and `handle_key` (typing, submitting prompt, `y`/`n` approval actions, `Esc` cancel, `/clear`, `/quit`).
  - `markdown.rs`: tests fenced code blocks, inline `` `code` ``, `**bold**`, headings, and bullets.
  - `render.rs`: renders `AppState` into `ratatui::backend::TestBackend` to verify zero panics across idle, streaming, and approval states.

## Boundaries

- **Always:** Enforce `CONSTRAINTS.md` (≤ 350 lines/file, zero `.unwrap()`/`.expect()` outside tests, zero clippy warnings, `cargo fmt` clean, release binary ≤ 6.5 MiB). Always restore terminal state on drop/exit.
- **Ask first:** Adding any crate beyond `ratatui` and `crossterm` (e.g. heavy syntax highlighters like `syntect`).
- **Never:** Start Tokio or enter raw mode on `--version`, `--help`, or `--prompt`; put business logic or LLM/tool execution directly in `tui/` (all logic stays in `engine/`).

## Success Criteria

1. `AppState` & `markdown.rs` pass unit tests covering streaming, tool badges, interactive `y`/`n` approvals, `Esc` cancel, slash commands, and markdown rendering.
2. `render.rs` renders cleanly to `ratatui::backend::TestBackend` across idle, streaming, and approval layouts without panicking.
3. `ruy --version` and `ruy --help` remain fast-path synchronous (cold start ≤ 5 ms).
4. **Zero `dead_code` exceptions** remain in `CONSTRAINTS.md`.
5. `./scripts/check.sh milestone` and `cargo test --workspace` pass 100%, and the release binary stays ≤ 6.5 MiB.

## Out of Scope (Deferred)

- Full tree-sitter / `syntect` syntax highlighting (adds ~2+ MiB to binary; deferred to V2).
- Mouse drag-to-select / custom themes / plugin UI panels (out of scope per opinionated harness intent).
- `/rewind` and `/replay` commands (explicitly out of scope in `docs/intent/ruy-v2.md`).

## Open Questions

1. Good with adding `ratatui` (`0.29`, minimal `crossterm` feature) and `crossterm` (`0.28`) to `Cargo.toml`?
2. Want `ruy` (with no flags) to start in `PermissionMode::Interactive` (asks `[y]/[n]` for `Write`/`Destructive` tools, auto-approves `ReadOnly` tools) as specified above?
