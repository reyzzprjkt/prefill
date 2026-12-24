# Implementation Plan: tools (ruy v2)

Source spec: `spec/SPEC-tools.md`
Prerequisite: `core-types` (completed, 12/12 tests, 357 KB release binary)
Status: **Completed** (38/38 tests passing, `./scripts/check.sh milestone` green)

## Overview
Implemented the 6 built-in workspace tools (`read_file`, `write_file`, `edit_file`, `search`, `list_dir`, `bash`), strict workspace path sandboxing, UTF-8-safe head+tail truncation, Unix process-group timeout cleanup, and a parallel-read / serial-write `ToolRunner` batch dispatcher.

## Architecture Decisions
- **Closed `enum` / direct dispatch (`ToolRunner`):** No `dyn ToolExecutor` or `async-trait`; direct pattern matching on tool names into typed arg structs keeps Rust simple and fast.
- **Split `files.rs` and `edit.rs` + `truncate.rs`:** Keeps every file cleanly ≤ 350 lines.
- **Process-group isolation (`process_group(0)` + `libc::killpg`):** Ensures timed-out `bash` commands never leave orphan child processes behind.
- **Temporary binary-crate `dead_code` exceptions (`E1`, `E2`):** Tracked in `CONSTRAINTS.md` until `engine` wires `types` and `tools`.

## Task List

### Phase 1: Safety & File Tools
- [x] Task 1: Add `tokio`, `libc`, `tempfile` deps + implement `sandbox.rs` and `truncate.rs`
- [x] Task 2: Implement `read_file` and atomic `write_file` in `files.rs`
- [x] Task 3: Implement `edit_file` (exact/fuzzy match + mismatch hints) in `edit.rs`

### Phase 2: Search, Shell & Batch Runner
- [x] Task 4: Implement `search` (`rg` + pure-Rust fallback) and `list_dir` in `search.rs`
- [x] Task 5: Implement `bash` (timeout, `killpg`, head+tail truncation) in `bash.rs`
- [x] Task 6: Implement compact JSON schemas and parallel-read / serial-write `ToolRunner` in `tools/mod.rs`
