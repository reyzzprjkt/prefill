# Module 5 Guide: `headless-cli` (and `ruy-evals`)

`headless-cli` completes **Phase 1 (Headless Core)** by wiring `cli` + `config` + `provider` + `tools` + `engine` + `session` + `metrics` into the real `ruy` binary, and reconnecting `crates/ruy-evals` as a pure subprocess benchmark harness.

## File Map

| File | Lines | Job |
| --- | --- | --- |
| `crates/ruy/src/main.rs` | 54 | Fast-path `--version` / `--help` (zero Tokio startup!), dispatches `--prompt` to `headless::run_headless`. |
| `crates/ruy/src/cli.rs` | 154 | CLI parser including `--prompt`, `--json`, `--provider`, `--model`, `--base-url`, `--reasoning`, `--max-turns`, `--session`. |
| `crates/ruy/src/headless.rs` | 283 | Builds the Tokio runtime on demand, wires `AgentEngine`, streams plain output or single-line `--json` `HeadlessOutput`, and handles `SIGINT`/`SIGTERM` telemetry flush. |
| `crates/ruy/src/headless_tests.rs` | 160 | Offline tests for `HeadlessOutput` JSON round-trip and multi-turn `execute_with_engine` in plain & `--json` modes. |
| `crates/ruy-evals/src/main.rs` | 636 | Pure-subprocess eval harness invoking `ruy --prompt ... --json` (or `--external-cmd` for `pi`, `opencode`, `fx`) in isolated temp workspaces. |

## Measured Phase 1 Footprint (`arm64` Release Build)

| Metric | `ruy v2` Measured | `CONSTRAINTS.md` Target | Comparison |
| --- | --- | --- | --- |
| Release binary size | **`2.63 MiB`** (`2,759,984 B`) | ≤ 6.5 MiB | 2.5x smaller than v0.3 (`6.7 MiB`), 2.85x smaller than `fx` (`7.5 MiB`) |
| Cold start (`--version`) | **`2.77 ms`** median | ≤ 5 ms | 17.6x faster than `opencode` (`48.9 ms`), 58x faster than `pi` (`160.7 ms`) |
| Peak RSS (`--version`) | **`1.98 MiB`** | ≤ 4 MiB | Half of our budget |
| Turn-1 prompt + 6 tools | **≤ 700 tokens** (`≤ 2,800 B`) | ≤ 900 tokens | Beats v0.3 (`1,080`), `pi` (`1,638`), `opencode` (`12,488`) |

## Key Design Decisions

1. **Why we didn't use `#[tokio::main]` on `fn main()`:**
   `#[tokio::main]` spins up worker threads on *every* invocation — even `ruy --version`! By building `tokio::runtime::Builder::new_multi_thread()` *only* inside `headless::run_headless()`, fast flags exit in `2.77 ms` with `1.98 MiB` RSS.
2. **Graceful `SIGTERM` / `SIGINT` telemetry flush:**
   In v0.3, when an eval harness timed out and sent `SIGTERM`, `ruy` died immediately and lost all token/turn metrics. In v2, `headless.rs` spawns a signal watcher that sends `UserCommand::Cancel` into `AgentEngine`, lets the engine emit `RunSummary` (`stop_reason: "cancelled"`), flushes the final `--json` line to stdout, and exits `130` (`SIGINT`) or `143` (`SIGTERM`).
3. **Why `ruy-evals` runs `ruy` as a subprocess (no `lib.rs`):**
   `crates/ruy` is a standalone binary crate. Running `ruy`, `pi`, `opencode`, and `fx` all as external subprocesses guarantees fair, apples-to-apples latency, token, and tool-error benchmarks.
