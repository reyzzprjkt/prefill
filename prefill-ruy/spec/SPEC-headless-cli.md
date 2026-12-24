# Spec: headless-cli — V1

Traces to capability map module: `headless-cli` (`spec/capability-map.md`)
Depends on: `core-types`, `tools`, `providers`, `engine`

## Objective

Wire the full `ruy v2` stack (`config` → `provider` → `tools` → `engine` → `session` → `metrics`) into `main.rs` for Phase 1 headless execution, add `SIGTERM`/`SIGINT` telemetry flushing, remove all temporary `dead_code` exceptions (`E1`–`E6`), and re-enable `crates/ruy-evals` in pure subprocess mode so we can run the Phase 1 Benchmark Gate against `pi`, `opencode`, and `fx`.

## Tech Stack

- Rust `edition = "2024"` inside workspace (`crates/ruy` + `crates/ruy-evals`)
- **Zero new external crates** — adds only the `"signal"` feature flag to existing `tokio` dependency in root `Cargo.toml` for `SIGTERM`/`SIGINT` handling.

## Commands

- Fast check: `./scripts/check.sh fast`
- Milestone check (full linked release binary ≤ 6.5 MiB): `./scripts/check.sh milestone`
- Workspace tests (both crates): `cargo test --workspace`
- Evals smoke test: `cargo run -p ruy-evals -- --help`

## Project Structure

Every `.rs` file in `crates/ruy/src` MUST stay ≤ 350 lines:

```text
crates/ruy/src/
├── main.rs         # Fast-path --version/--help (zero Tokio startup!), dispatches --prompt to headless::run
├── cli.rs          # Add optional --session <PATH> flag alongside existing flags
└── headless.rs     # Headless runner: plain streaming & --json output, SIGTERM/SIGINT cancel + telemetry flush

crates/ruy-evals/
├── Cargo.toml      # Pure subprocess runner (removes `ruy` library dep & `anyhow`)
└── src/main.rs     # Runs `ruy` (or `--external-cmd`) as a subprocess per eval task, parses `--json` metrics
```

## Key Behaviors & Invariants

1. **Zero-overhead `--version` / `--help`:** `main.rs` handles `--version` and `--help` *before* creating a `tokio::runtime::Runtime`, keeping cold start ≤ 5 ms and idle RSS ≤ 4 MiB.
2. **Plain mode vs `--json` mode (`headless.rs`):**
   - Plain mode streams `TextDelta` live to stdout and logs concise tool activity (`[tool] read_file ...`) + summary metrics to stderr.
   - `--json` mode emits exactly one structured JSON object (`HeadlessOutput`: `version`, `provider`, `model`, `final_text`, `metrics` including `cache_hit_ratio` and `tool_error_rate`) to stdout on completion or signal cancellation.
3. **Graceful `SIGTERM` / `SIGINT` flush:** Listens for `SIGTERM` (Unix) and `SIGINT`, sends `UserCommand::Cancel` to `AgentEngine`, waits briefly for `Done(RunSummary)`, flushes final `--json` telemetry so eval harnesses never lose metrics on timeout, and exits `130` (`SIGINT`) / `143` (`SIGTERM`).
4. **Zero `dead_code` exceptions:** Once `main.rs` wires `headless` → `engine` → `provider` + `tools` + `session` + `metrics`, remove `E1`–`E6` from `CONSTRAINTS.md` (and delete `#![allow(dead_code)]` from those modules).
5. **Pure-subprocess `ruy-evals`:** Re-enable `"crates/ruy-evals"` in root `Cargo.toml` and refactor it to invoke `ruy --prompt ... --json` (or `--external-cmd`) as an external binary, measuring pass rate, tokens, cache hit %, tool error %, and duration uniformly across harnesses.

## Testing Strategy

- `headless.rs`: unit tests for `HeadlessOutput` JSON serialization (`cache_hit_ratio`, `tool_error_rate`, `stop_reason`) and offline headless run using `MockProvider` + `tempfile` workspace.
- `ruy-evals`: unit tests for CLI flag parsing, `HeadlessOutput` JSON parsing, and task verification (`expected_substrings`, `expected_files`, `verify_cmd`).
- Milestone verification: `./scripts/check.sh milestone` + `cargo test --workspace` + real release binary size & cold-start check recorded in `CONSTRAINTS.md`.

## Boundaries

- **Always:** Enforce `CONSTRAINTS.md` (≤ 350 lines/file in `crates/ruy/src`, zero `.unwrap()`/`.expect()` outside tests, zero clippy warnings, `cargo fmt` clean).
- **Ask first:** Adding any new crate beyond `tokio`'s `"signal"` feature; running live paid API benchmarks.
- **Never:** Start the Tokio runtime on `--version` or `--help`; lose telemetry output on `SIGTERM`; re-introduce a `crates/ruy/src/lib.rs` (binary-only invariant).

## Success Criteria

1. `ruy --version` and `ruy --help` run without starting Tokio (cold start ≤ 5 ms).
2. `ruy --prompt ... --json` streams through `AgentEngine`, flushes valid `HeadlessOutput` JSON on completion or `SIGTERM`, and writes JSONL when `--session <PATH>` is given.
3. All temporary `dead_code` exceptions (`E1`–`E6`) are cleaned up where wired, and `./scripts/check.sh milestone` passes with the full linked release binary ≤ 6.5 MiB.
4. `crates/ruy-evals` compiles and passes unit tests as a pure subprocess harness with zero library coupling to `crates/ruy`.

## Out of Scope (Deferred)

- Interactive full-screen `ratatui` TUI (`tui` module) — gated behind Phase 1 Benchmark Gate.
- Running live paid SWE-bench Verified 50-task suite — user will trigger with API keys after Module 5 lands.

## Open Questions

1. Good with adding `"signal"` to our existing `tokio` features in `Cargo.toml` (for `SIGTERM`/`SIGINT` telemetry flush) and adding an optional `--session <PATH>` CLI flag?
