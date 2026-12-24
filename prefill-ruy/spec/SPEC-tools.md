# Spec: tools — V1

Traces to capability map module: `tools` (`spec/capability-map.md`)
Depends on: `core-types`

## Objective

Build the 6 built-in workspace tools (`read_file`, `write_file`, `edit_file`, `search`, `list_dir`, `bash`), workspace path sandboxing, and a parallel-read / serial-write batch dispatcher for `ruy v2`.

This module directly drives three core benchmark targets in `CONSTRAINTS.md`:
- **Tool-call error rate ≤ 2.5%:** Actionable error messages, exact-then-fuzzy `edit_file` matching, and nearby-line mismatch hints so models self-correct in one turn instead of looping.
- **Low token usage & Turn-1 overhead ≤ 900 tokens:** Compact JSON schemas for the 6 tools and bounded head+tail output truncation so no tool call blows up context.
- **Fast task duration ≤ 60s:** Concurrent execution of read-only tool batches (`read_file`, `search`, `list_dir`) with serial barriers for mutating tools (`write_file`, `edit_file`, `bash`), plus guaranteed process-group teardown on `bash` timeouts.

## Tech Stack

- Rust `edition = "2024"` inside binary crate `crates/ruy`
- Existing deps: `serde`, `serde_json`, `thiserror`
- New runtime deps:
  - `tokio` (`features = ["rt-multi-thread", "macros", "process", "io-util", "time", "sync", "fs"]`)
  - `libc` (Unix `killpg` for process-group cleanup)
- New dev-only dep:
  - `tempfile` (isolated temp workspaces for tests)

## Commands

- Fast check (after every slice): `./scripts/check.sh fast`
- Milestone check (release build + binary size): `./scripts/check.sh milestone`
- Single module tests: `cargo test -p ruy tools::`

## Project Structure

Every `.rs` file in `crates/ruy/src/tools/` MUST stay ≤ 350 lines:

```text
crates/ruy/src/tools/
├── mod.rs       # ToolCall/ToolOutput, compact JSON schemas, ToolRunner, parallel-read/serial-write batching
├── sandbox.rs   # WorkspaceRoot path resolution, canonicalization, symlink-escape rejection
├── truncate.rs  # UTF-8-safe head+tail output truncation with byte/line metadata
├── files.rs     # read_file (line-numbered), write_file (atomic)
├── edit.rs      # edit_file (exact/fuzzy match + nearby-line mismatch hints)
├── search.rs    # search (ripgrep subprocess with pure-Rust fallback) & list_dir
└── bash.rs      # Shell execution, timeout, head+tail capture, Unix process-group kill (killpg)
```

## Tool Contracts

| Tool | Read-Only? | Required Args | Optional Args | Key Behavior & Limits |
| --- | --- | --- | --- | --- |
| `read_file` | Yes | `path` | `offset` (1-indexed line), `limit` (default 200 lines) | Line-numbered output (`  12 \| code`), rejects binary files, truncates lines > 2,000 chars and total output at 32 KiB. |
| `write_file` | No | `path`, `content` | — | Creates parent dirs, writes via temp file + atomic rename in same directory. |
| `edit_file` | No | `path`, `old_str`, `new_str` | — | Single-match-only for V1. Rejects empty `old_str`. Tries exact match first; if 0 matches, tries unique trimmed-line match. If >1 match, returns matching line numbers. If 0 matches, returns closest nearby lines as a hint. Writes atomically. |
| `search` | Yes | `pattern` | `path` (default `.`), `glob`, `max_results` (default 50) | Runs `rg` if available, falls back to recursive Rust substring search. Skips `.git`, `target`, `node_modules`. Output capped at 32 KiB. |
| `list_dir` | Yes | — | `path` (default `.`), `depth` (default 2) | Sorted entries (`dir/` suffix for directories), skips `.git`, `target`, `node_modules`, capped at 200 entries. |
| `bash` | No | `command` | `timeout_secs` (default 30, max 300) | Spawns `sh -c <command>` in its own process group (`process_group(0)`). On timeout, sends `SIGKILL` to `-pgid` (`killpg`) and returns partial output + timeout note. Output capped at 32 KiB (head + tail). |

## Code Style

Closed `enum` dispatch, zero `.unwrap()` / `.expect()` outside `#[cfg(test)]`, and `ToolOutput` always returned cleanly (tool failures are data for the LLM, never process panics).

## Testing Strategy

- All unit & integration tests live in `#[cfg(test)] mod tests` inside each module under `crates/ruy/src/tools/`.
- Filesystem tests use `tempfile::tempdir()` — never touch the real repository workspace.
- Every tool has tests covering happy path, edge cases, and error paths.

## Boundaries

- **Always:** Enforce `CONSTRAINTS.md` (≤ 350 lines/file, zero `.unwrap()` in runtime code, zero clippy warnings, `cargo fmt` clean). Return invalid tool arguments as `ToolOutput { is_error: true }` with a concise schema hint.
- **Ask first:** Adding any dependency beyond `tokio`, `libc`, and `tempfile`; changing tool names or JSON parameter names after approval.
- **Never:** Allow file tools to read or write outside `WorkspaceRoot`; leave orphan child processes after a `bash` timeout; panic on malformed JSON arguments or non-UTF-8 command output.

## Success Criteria

1. `sandbox.rs` blocks `..` traversal and symlinks pointing outside the workspace root, while allowing creating new files inside the workspace whose parent directories don't exist yet.
2. `truncate.rs` truncates large UTF-8 strings safely without panicking, preserving head + tail and reporting omitted byte/line counts.
3. `files.rs` and `edit.rs` pass tests for line-numbered `read_file` with `offset`/`limit`, binary rejection, atomic `write_file`, exact & whitespace-fuzzy `edit_file`, ambiguous match reporting, and nearby-line mismatch hints.
4. `search.rs` passes tests for both `rg` and pure-Rust fallback search plus `list_dir` depth & ignore filtering.
5. `bash.rs` captures combined stdout/stderr, truncates output > 32 KiB, and on timeout kills both the shell and any background child process spawned by it.
6. `mod.rs` exports compact JSON tool definitions (all 6 schemas combined ≤ 450 tokens) and runs read-only batches concurrently while serializing mutating tools.
7. `./scripts/check.sh milestone` passes with 100% green tests and release binary size well below the 6.5 MiB limit.

## Out of Scope (Deferred)

- Permission confirmation prompts & risk classification — owned by `engine/permissions.rs` (Module 4).
- Live streaming of `bash` output chunks to the TUI — deferred until `engine` / `tui` wiring.
- `replace_all` flag on `edit_file` — V2 backlog (V1 is single-match-only).
- Image/PDF/notebook file reading & Windows `JobObject` process-group killing — V2 backlog.
