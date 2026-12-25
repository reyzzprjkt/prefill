# Module 6 Guide: `tui` (Full-Screen Interactive Terminal UI)

`tui` is the Claude Code / OpenCode-style interactive interface for `ruy v2`. It launches automatically whenever you run `ruy` with no `--prompt` flag, and talks to `AgentEngine::run_loop` strictly over the existing `UserCommand` / `AgentEvent` channels — zero LLM or tool logic lives in `tui/`.

## File Map

| File | Lines | Job |
| --- | --- | --- |
| `crates/ruy/src/tui/mod.rs` | 163 | `TerminalGuard` (RAII raw mode + alt screen cleanup) and `run_tui()` wiring `AgentEngine::run_loop` + 33 ms `crossterm` poll loop. |
| `crates/ruy/src/tui/app.rs` | 234 | Pure `AppState`, `FeedItem`, `PendingApproval`, `UiAction`, and `handle_key()` (typing, history, scroll, `y`/`n`/`Esc` approvals, `/help`, `/clear`, `/quit`). |
| `crates/ruy/src/tui/app_events.rs` | 162 | `AppState::handle_agent_event()` — streams text/thinking into live buffers, updates tool cards, tracks tokens/cache %, and handles compaction/error notices. |
| `crates/ruy/src/tui/app_tests.rs` | 184 | Offline unit tests for streaming, metrics, interactive approvals, history, slash commands, and `Ctrl+C` cancel-vs-quit. |
| `crates/ruy/src/tui/markdown.rs` | 199 | Zero-dependency Markdown → `ratatui::text::Line` renderer (fenced code blocks, headings, bullets, inline `` `code` ``, `**bold**`). |
| `crates/ruy/src/tui/render.rs` | 301 | Full-screen `ratatui` layout (header bar, scrollable transcript, conditional approval banner, composer, live status bar) + `TestBackend` snapshot test. |

## Keybindings & Slash Commands

| Key / Command | Action |
| --- | --- |
| `Enter` | Send prompt (or execute `/help`, `/clear`, `/quit`, `/exit`) |
| `Alt+Enter` / `Shift+Enter` | Insert newline in multi-line composer |
| `y` / `n` (when approval banner is open) | Approve / Deny pending `Write` or `Destructive` tool call |
| `Esc` | Cancel active turn (or deny pending approval) |
| `PageUp` / `PageDown` (`Ctrl+U` / `Ctrl+D`) | Scroll transcript up/down |
| `Up` / `Down` | Cycle prompt history |
| `Ctrl+C` | Cancel active turn if busy; quit cleanly if idle |

## Key Design Decisions & Rust Concepts

1. **RAII `TerminalGuard` (`impl Drop for TerminalGuard`):**
   Switching a terminal into raw mode + alternate screen can leave the user's shell broken if the app exits early on an error. Putting `LeaveAlternateScreen` and `disable_raw_mode()` inside `Drop` guarantees Rust automatically restores the terminal on *every* exit path.
2. **Pure `AppState` + `ratatui::backend::TestBackend`:**
   Because `handle_key` and `handle_agent_event` take plain structs instead of touching a live TTY, and `draw()` renders into `TestBackend::new(100, 30)`, the entire UI state machine and layout are unit-tested in milliseconds inside `cargo test`.
3. **Only +241 KB binary impact:**
   Using `ratatui` with `default-features = false, features = ["crossterm"]` and our own 199-line `markdown.rs` (instead of heavy `syntect` syntax tables) added just 241 KB, keeping the full release binary at **`2.86 MiB`**.
