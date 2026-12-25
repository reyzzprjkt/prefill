# ruy (v2)

An opinionated, single-binary Rust coding agent CLI engineered for minimal token overhead, near-zero tool errors, and instant startup — with both a headless `--prompt`/`--json` mode and a full-screen `ratatui` TUI.

## Footprint (`arm64` Release Build)

| Metric | `ruy v2` | Target | Comparison |
| --- | ---: | ---: | --- |
| Release binary size | **`2.88 MiB`** (`3.02 MB`) | ≤ 6.5 MiB | 2.3× smaller than `ruy` v0.3 (`6.7 MB`), 2.6× smaller than `fx` (`7.5 MiB`) |
| Cold start (`--version`) | **`2.91 ms`** median | ≤ 5 ms | 16.8× faster than `opencode` (`48.9 ms`), 55× faster than `pi` (`160.7 ms`) |
| Peak RSS (`--version`) | **`1.94 MiB`** | ≤ 4 MiB | Half of budget |
| Turn-1 input tokens (`"Reply with OK"`) | **`789`** | ≤ 900 | 6.1× smaller than `fx` (`4,847`), 10.6× smaller than `pi` (`8,350`), 11.7× smaller than `codex` (`9,229`), 19.8× smaller than `opencode` (`15,640`) |

## Benchmarks: SWE-bench Verified (20 Stratified Tasks, 5 Harnesses)

Evaluated sequentially on the same 20 stratified SWE-bench Verified tasks across 7 repositories (`astropy`, `django`, `matplotlib`, `seaborn`, `flask`, `requests`, `xarray`) using **`opencode-go` / `deepseek-v4.1-flash`** with official SWE-bench Docker test grading (`benchmarks/swebench/run_eval.py`).

| Harness | Resolved | Resolve Rate | Avg Duration | Avg Total Tokens | Cache Hit % | Tool Calls | Tool Error Rate |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **`ruy v2` (optimized, `low` default)** | `17/20` | `85.0%` | `70.4s` | **`218.6k`** | `91.8%` | **`338`** | **`0.3%`** *(1/338)* |
| `ruy v2` (baseline, `medium` default) | `18/20` | `90.0%` | `89.3s` | `378.6k` | **`93.7%`** | `485` | `0.4%` *(2/485)* |
| `pi` (v1.10.0) | `19/20` | `95.0%` | `67.7s` | `282.8k` | `90.3%` | `369` | `12.2%` |
| `opencode` (v2.4.3) | `18/20` | `90.0%` | **`43.7s`** | `375.8k` | `92.0%` | `339` | `0.0%` |
| `codex` (v0.180.0) | `19/20` | `95.0%` | `105.3s` | `588.0k` | `93.1%` | `623` | `13.3%` |
| `fx` (v0.0.21) | `16/20` | `80.0%` | `54.6s` | `333.0k` | `90.6%` | `411` | `12.2%` |

- **#1 Token Efficiency (`218.6k` avg):** 23% fewer tokens than `pi`, 34% fewer than `fx`, 42% fewer than `opencode`, and 2.7× fewer than `codex`.
- **#1 Fewest Tool Calls (`338`) & `0.3%` Tool Error Rate:** 1 error across 338 calls vs `12.2%–13.3%` on `pi`, `fx`, and `codex`.
- Full per-task breakdown & raw JSONL artifacts: [benchmarks/swebench/REPORT.md](benchmarks/swebench/REPORT.md) and [benchmarks/swebench/REPORT_before_opt.md](benchmarks/swebench/REPORT_before_opt.md).

## Quickstart

```bash
# Build release binary
cargo build --release -p ruy

# Launch full-screen interactive TUI
./target/release/ruy

# Run a single headless prompt with structured JSON telemetry
./target/release/ruy --provider opencode-go --prompt "Summarize this repository" --json

# Run all quality gates (fmt, clippy -D warnings, tests, ≤350 lines/file, release size ≤6.5 MiB)
./scripts/check.sh milestone
```

## Supported Providers

Built-in presets in `crates/ruy/src/presets.rs` (plus any custom OpenAI-compatible endpoint via `--base-url`):
`anthropic` (`claude`), `openai`, `gemini` (`google`), `mistral`, `openrouter`, `deepseek`, `xai` (`grok`), `gateway` (`vercel`, `vercel-pass`, `ai-gateway`), `opencode` (`zen`), `opencode-go` (`go`), and `ollama` (`local`).

Config precedence: **CLI flags > process env > `./.env` > `~/.config/ruy/.env`**.

## Documentation

- **Beginner-friendly module guides:** [docs/guide/README.md](docs/guide/README.md) (`core-types`, `tools`, `providers`, `engine`, `headless-cli`, `tui`)
- **System architecture:** [docs/architecture/MAP.md](docs/architecture/MAP.md) (`HLD`, `LLD`, `FAILURE-MODES`, `SCALE-PERF`)
- **Quality contract:** [CONSTRAINTS.md](CONSTRAINTS.md)
