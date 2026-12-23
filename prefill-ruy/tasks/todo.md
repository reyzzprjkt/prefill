# Tasks: core-types

## Task 1: Reset `crates/ruy` workspace skeleton & `error.rs`
**Description:** Clean v0.3 files from `crates/ruy/src`, comment out `crates/ruy-evals` in root `Cargo.toml`, configure minimal `crates/ruy/Cargo.toml` (`serde`, `serde_json`, `thiserror`), and add `error.rs` + minimal `main.rs` with compile-time unwrap/expect denial.
**Acceptance criteria:**
- [ ] `crates/ruy/src/` contains only `main.rs` and `error.rs`
- [ ] `RuyError` implements `std::error::Error` via `thiserror` with `InvalidArg`, `MissingApiKey`, `Config`, and `Io` variants
- [ ] `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]` is active
**Verification:**
- [ ] `./scripts/check.sh fast` passes
- [ ] `cargo run -p ruy -- --version` prints version and exits `0`
**Dependencies:** None
**Files likely touched:** `Cargo.toml`, `crates/ruy/Cargo.toml`, `crates/ruy/src/main.rs`, `crates/ruy/src/error.rs`
**Estimated scope:** Small (4 files, skeleton reset)

## Task 2: Implement core domain types (`types.rs`)
**Description:** Define `Role`, `ContentBlock` (`Text`, `Thinking`, `ToolUse`, `ToolResult`), `Message`, `TokenUsage` (with `add` / `total` / `cache_hit_ratio`), and `ReasoningEffort` (`Off | Low | Medium | High`) with unit tests written first (TDD).
**Acceptance criteria:**
- [ ] All types derive `Debug, Clone, PartialEq, Eq, Serialize, Deserialize` where appropriate
- [ ] `ReasoningEffort::parse` accepts `off|low|medium|high` case-insensitively and returns `RuyError::InvalidArg` on unknown values
- [ ] `TokenUsage` tracks `input`, `output`, `cache_read`, `cache_write` with saturating addition and safe `cache_hit_ratio()` (returns `0.0` when total input is `0`)
**Verification:**
- [ ] `./scripts/check.sh fast` passes
**Dependencies:** Task 1
**Files likely touched:** `crates/ruy/src/types.rs`, `crates/ruy/src/main.rs`
**Estimated scope:** Small (2 files)

## Checkpoint 1: After Tasks 1–2
- [ ] `./scripts/check.sh fast` passes with zero warnings

## Task 3: Implement CLI argument parser (`cli.rs`) and wire `main.rs`
**Description:** Build a pure `CliArgs::parse_from(args)` parser supporting `--prompt`, `--json`, `--provider`, `--model`, `--base-url`, `--reasoning`, `--max-turns`, `--version`, and `--help`, returning structured `RuyError::InvalidArg` on unknown flags or missing values.
**Acceptance criteria:**
- [ ] Handles all flags cleanly with unit tests covering happy paths and invalid inputs
- [ ] `--version` prints `ruy <version>` and exits `0`; `--help` prints concise usage and exits `0`
- [ ] Unknown flags print an error to stderr and exit non-zero
**Verification:**
- [ ] `./scripts/check.sh fast` passes
- [ ] Manual check: `cargo run -p ruy -- --help` and `cargo run -p ruy -- --bad-flag`
**Dependencies:** Task 2
**Files likely touched:** `crates/ruy/src/cli.rs`, `crates/ruy/src/main.rs`
**Estimated scope:** Small (2 files)

## Task 4: Implement provider config & `SecretString` (`config.rs`)
**Description:** Implement `SecretString` (redacted `Debug`), `ProviderKind` (`Anthropic | OpenAiCompat`), minimal `.env` file parser, and `Config::resolve` with precedence `CLI flags > process env > ./.env > ~/.config/ruy/.env`.
**Acceptance criteria:**
- [ ] `format!("{:?}", secret)` always yields `"[REDACTED]"`
- [ ] `.env` parser handles `#` comments, blank lines, optional `export ` prefix, and single/double-quoted values
- [ ] Precedence and auto-detection (Anthropic vs OpenAI-compatible presets: OpenAI, OpenRouter, DeepSeek, Ollama) verified by pure unit tests
**Verification:**
- [ ] `./scripts/check.sh milestone` passes (release binary ≤ 6.5 MiB)
**Dependencies:** Task 3
**Files likely touched:** `crates/ruy/src/config.rs`, `crates/ruy/src/main.rs`
**Estimated scope:** Small (2 files)

## Checkpoint 2: Complete (`core-types`)
- [ ] `./scripts/check.sh milestone` passes
- [ ] Record Slice 1 release binary size & cold start in `CONSTRAINTS.md`
- [ ] Human review before committing `core-types`
