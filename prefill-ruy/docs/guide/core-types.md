# Module 1 Guide: `core-types`

`core-types` is the foundation of `ruy v2`. It has zero network or async code — just clean data types, CLI parsing, and configuration loading.

## File Map

| File | Job |
| --- | --- |
| `crates/ruy/src/main.rs` | Entry point: enables compile-time `unwrap`/`expect` denial, wires CLI + config, returns `ExitCode`. |
| `crates/ruy/src/error.rs` | `RuyError` enum for user-facing CLI/config errors (powered by `thiserror`). |
| `crates/ruy/src/types.rs` | Core conversation data model: `Role`, `ContentBlock`, `Message`, `TokenUsage`, `ReasoningEffort`. |
| `crates/ruy/src/cli.rs` | Hand-written `CliArgs::parse_from` (no `clap` dependency, keeping binary size tiny). |
| `crates/ruy/src/config.rs` | `SecretString` (redacted `Debug`), `.env` parser, and `Config::resolve` (alias + fallback env var lookup). |
| `crates/ruy/src/presets.rs` | All 11 built-in provider presets (`anthropic`, `openai`, `gemini`, `mistral`, `openrouter`, `deepseek`, `xai`, `gateway`/`vercel`/`vercel-pass`, `opencode`/`zen`, `opencode-go`, `ollama`). |

## How Data Flows on Startup

1. `main()` calls `run()` and converts `Ok(())` → `ExitCode::SUCCESS` or `Err(err)` → prints `error: {err}` to stderr and returns `ExitCode::FAILURE`.
2. `CliArgs::parse_from(std::env::args().skip(1))` parses flags like `--prompt`, `--provider`, `--model`, `--reasoning`, `--max-turns`, and `--json`.
3. `Config::load(&args)` merges values in strict precedence order:
   **CLI flags > process env vars > `./.env` > `~/.config/ruy/.env`**.
4. API keys are wrapped in `SecretString(String)` whose custom `Debug` implementation always prints `"[REDACTED]"`, so accidental `{config:?}` logs can never leak keys.

## Key Rust Concepts Used Here

- **`#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]`** in `main.rs`: Tells Clippy to reject any `.unwrap()` or `.expect()` in production code (so `ruy` never crashes on bad input), while still allowing them inside `#[cfg(test)]` unit tests.
- **`#[serde(tag = "type", rename_all = "snake_case")]`** on `ContentBlock`: Automatically serializes Rust enum variants into JSON objects with a `"type"` field (`"text"`, `"thinking"`, `"tool_use"`, `"tool_result"`).
- **Pure core + thin shell (`Config::resolve` vs `Config::load`)**: `Config::resolve` takes a plain `HashMap<String, String>` instead of reading real env vars or disk files, making every precedence edge case 100% unit-testable without side effects.
