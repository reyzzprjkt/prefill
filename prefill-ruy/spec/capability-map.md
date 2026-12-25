# Capability Map: ruy v2

| Module id | Responsibility | Depends on |
| --- | --- | --- |
| `core-types` | Domain types (`Message`, `ToolCall`, `ToolResult`, `TokenUsage`, `RuyError`), config/env loading, CLI flags | — |
| `providers` | Anthropic native (`/v1/messages` + cache breakpoints) & OpenAI-compat SSE streaming, retries, tool-call reassembly, `MockProvider` | `core-types` |
| `tools` | Workspace path sandbox, 6 built-in tools (`read_file`, `write_file`, `edit_file`, `search`, `list_dir`, `bash`), parallel read / serial write execution, truncation & edit-mismatch hints | `core-types` |
| `engine` | Agent state machine, `mpsc` command/event loop, permission risk classifier, budget & loop breaker, prefix-preserving compaction, JSONL sessions & metrics | `core-types`, `providers`, `tools` |
| `headless-cli` | Phase 1 runner (`--prompt`, `--json`, `SIGTERM` metric flush, exit codes) + `ruy-evals` subprocess integration | `engine` |
| `tui` | Phase 2 full-screen Claude Code / OpenCode-style `ratatui` TUI *(gated behind Phase 1 benchmarks)* | `engine` |

Build order: `core-types` → `providers`, `tools` → `engine` → `headless-cli` → **[Phase 1 Benchmark Gate]** → `tui`
