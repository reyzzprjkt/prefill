# Spec: core-types — V1

Module id: `core-types` (see [capability-map.md](./capability-map.md))

## Objective
Establish the clean, minimal Rust foundation for `ruy` v2: reset `crates/ruy` from v0.3 into a fresh standalone binary crate, define the core domain data types (`Message`, `ContentBlock`, `ToolCall`, `ToolResult`, `TokenUsage`, `ReasoningEffort`, `RuyError`), load provider config cleanly from environment variables and `.env` files, and parse CLI arguments (`--prompt`, `--json`, `--provider`, `--model`, `--reasoning`, `--version`, `--help`) with zero external CLI-macro bloat.

## Tech Stack
- **Language:** Rust (edition 2024, workspace version `0.4.0-dev`)
- **Minimal dependencies for `core-types`:**
  - `serde = { version = "1", features = ["derive"] }`
  - `serde_json = "1"`
  - `thiserror = "2"`
  *(No `clap` derive macros — hand-written arg parser keeps binary size tiny and compile times fast!)*

## Commands
- Format check: `cargo fmt --all -- --check`
- Lint: `cargo clippy -p ruy --all-targets -- -D warnings`
- Test: `cargo test -p ruy`
- Fast gate: `./scripts/check.sh fast`
- Release build + size gate: `./scripts/check.sh milestone`

## Project Structure
```text
crates/ruy/
├── Cargo.toml
└── src/
    ├── main.rs      # Entrypoint, #![deny(clippy::unwrap_used)], CLI dispatch
    ├── cli.rs       # Hand-written CLI argument parser (CliArgs)
    ├── config.rs    # ProviderKind (Anthropic | OpenAiCompat), env & .env loading
    ├── error.rs     # RuyError enum via thiserror
    └── types.rs     # Message, Role, ContentBlock, ToolCall, ToolResult, TokenUsage, ReasoningEffort
```
*(Every `.rs` file stays ≤ 350 lines per `CONSTRAINTS.md`.)*

## Code Style
Prefer plain `enum`s, explicit `Result<T, RuyError>`, and `?` error propagation. Never `.unwrap()` or `.expect()` outside `#[cfg(test)]`.

```rust
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RuyError {
    #[error("invalid CLI argument: {0}")]
    InvalidArg(String),

    #[error("missing API key for provider '{provider}' (set {env_var})")]
    MissingApiKey { provider: &'static str, env_var: &'static str },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
```

## Testing Strategy
- Inline `#[cfg(test)] mod tests` in `cli.rs`, `config.rs`, and `types.rs`.
- Pure unit tests (no network, no real home-dir mutation — pass temp paths / slices of env pairs into pure helper functions).
- Must cover: valid/invalid CLI flags, `--version`/`--help`, `.env` parsing (quotes, comments, precedence: process env > `./.env` > `~/.config/ruy/.env`), provider auto-detection, JSON round-trip of `Message` and `TokenUsage`, and `TokenUsage` arithmetic.

## Boundaries
- **Always:** Run `./scripts/check.sh fast` after every task; keep files ≤ 350 lines; return `Result<T, RuyError>`.
- **Ask first:** Adding any new crate to `Cargo.toml`; changing `crates/ruy-evals` or workspace `Cargo.toml`.
- **Never:** Commit secrets; use `.unwrap()`/`.expect()` outside tests; add plugin/MCP/library (`lib.rs`) surfaces; weaken `CONSTRAINTS.md`.

## Success Criteria
1. `crates/ruy` builds as a standalone binary with zero warnings (`./scripts/check.sh fast` passes).
2. `./target/release/ruy --version` prints version, exits `0`, runs in ≤ 5 ms cold start, and binary size is recorded in `CONSTRAINTS.md` (well under 6.5 MB).
3. `CliArgs::parse` handles `--prompt`, `--json`, `--provider`, `--model`, `--base-url`, `--reasoning`, `--max-turns`, `--version`, `--help`, and rejects unknown flags with a clear error message and non-zero exit code.
4. `Config::load` resolves `Anthropic` (`ANTHROPIC_API_KEY`) or `OpenAiCompat` (`OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `DEEPSEEK_API_KEY`, or custom `--base-url`) with deterministic precedence (`CLI flag > process env > ./.env > ~/.config/ruy/.env`) and never logs or prints secret values in `Debug` output.
5. `types.rs` cleanly models `Message`, `Role`, `ContentBlock` (`Text`, `Thinking`, `ToolUse`, `ToolResult`), `TokenUsage` (input, output, cache_read, cache_write), and `ReasoningEffort` (`Off | Low | Medium | High`) with full unit test coverage.

## Out of Scope (Deferred)
- Provider HTTP/SSE networking (`providers` spec)
- Tool execution & sandbox (`tools` spec)
- Agent loop & compaction (`engine` spec)
- Interactive key-setup modal (`tui` spec — Phase 2)

## Open Questions
1. **Workspace decoupling of `ruy-evals`:** When we wipe `crates/ruy` in Slice 1, `crates/ruy-evals` will fail to compile if it stays in `Cargo.toml` workspace members while still importing `ruy::...`. Should we temporarily comment out `"crates/ruy-evals"` from workspace `members` during `core-types`..`engine` and refactor `ruy-evals` to pure subprocess mode in `headless-cli`, OR refactor `ruy-evals` up front?
2. **Debug redaction of API keys:** Confirm you're happy with wrapping the API key in a tiny `SecretString(String)` newtype whose `Debug` impl prints `"[REDACTED]"` so keys can never accidentally leak into logs or error output.
