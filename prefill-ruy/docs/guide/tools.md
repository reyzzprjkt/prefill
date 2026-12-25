# Module 2 Guide: `tools`

`tools` gives the coding agent its 6 hands inside a workspace: `read_file`, `write_file`, `edit_file`, `search`, `list_dir`, and `bash`. Every file in `crates/ruy/src/tools/` is kept ≤ 350 lines and has one single responsibility.

## File Map

| File | Lines | Job |
| --- | --- | --- |
| `crates/ruy/src/tools/sandbox.rs` | 147 | Enforces that file paths never escape the workspace root (blocks `..` traversal and escaping symlinks). |
| `crates/ruy/src/tools/truncate.rs` | 82 | UTF-8-safe head+tail truncation (32 KiB cap) so giant outputs never blow up LLM context. |
| `crates/ruy/src/tools/files.rs` | 274 | `read_file` (1-indexed line numbers, binary sniffing, offset/limit) and atomic `write_file`. |
| `crates/ruy/src/tools/edit.rs` | 322 | `edit_file` (exact match → trimmed-line match → nearby-line mismatch hints). |
| `crates/ruy/src/tools/search.rs` | 348 | `search` (`rg` subprocess with pure-Rust recursive fallback) and `list_dir`. |
| `crates/ruy/src/tools/bash.rs` | 215 | Runs `sh -c` in its own Unix process group with bounded pipe capture and `killpg` timeout cleanup. |
| `crates/ruy/src/tools/mod.rs` | 350 | `ToolCall`, `ToolOutput`, compact JSON schemas (≤ 1,800 bytes total), and `ToolRunner` parallel-read / serial-write batcher. |

## How a Tool Batch Executes

```text
LLM emits [read_file(a), read_file(b), edit_file(a), read_file(a)]
                         │
                         ▼
               ToolRunner::execute_batch
                 ├── Run 1 (read-only): [read_file(a), read_file(b)]  ──► run CONCURRENTLY via JoinSet
                 ├── Barrier (mutating): edit_file(a)                 ──► runs ALONE, waits to finish
                 └── Run 2 (read-only): [read_file(a)]                ──► sees the updated file!
```

1. **Errors are data, not panics:** Every tool returns `Result<String, String>`, which `ToolRunner::execute_one` turns into `ToolOutput { tool_use_id, content, is_error: true }`. If the LLM passes bad JSON or an unknown tool name, it gets a concise hint and self-corrects on the next turn.
2. **Why `edit.rs` has 3 passes:** Tool-call error rate is one of our main benchmarks (≤ 2.5%). Pass 1 tries an exact substring match. If indentation is slightly off, Pass 2 tries a unique trimmed-line block match. If multiple places match, it lists every matching line number. If nothing matches, Pass 3 scores lines in the file and returns the 5 closest lines so the LLM doesn't guess blindly.
3. **Why `files.rs` uses `atomic_write`:** Writing directly to `foo.rs` can leave a half-written file if interrupted. Instead, `atomic_write` writes to a unique temporary file in the same directory and calls `fs::rename` (which is atomic on POSIX filesystems).
4. **Why `bash.rs` uses `process_group(0)` + `killpg`:** Killing only the parent `sh` process leaves background children (like a hung test runner or `sleep`) alive and holding stdout open. Putting the shell in its own process group (`process_group(0)`) lets us kill the entire tree with one `libc::killpg(pid, SIGKILL)` call on timeout.

## Key Rust Concepts Used Here

- **`PathBuf` vs `&Path` (just like `String` vs `&str`):** `PathBuf` owns a path on the heap; `&Path` borrows one. `impl AsRef<Path>` lets callers pass `&str`, `String`, `&Path`, or `PathBuf` seamlessly.
- **UTF-8 char boundaries (`is_char_boundary`):** Rust strings are UTF-8 byte arrays. Slicing in the middle of a multi-byte character (like `🦀`, 4 bytes) panics, so `truncate.rs` steps to the nearest `is_char_boundary` first.
- **`tokio::task::JoinSet`:** Spawns multiple async tasks (our concurrent read-only tools) and collects their `(offset, ToolOutput)` results as they finish, then re-orders them into the exact original call order.
- **`Arc<Mutex<Vec<u8>>>` in `bash.rs`:** `Arc` (Atomic Reference Count) lets two async tasks share ownership of a buffer; `Mutex` ensures safe mutable access. That lets background tasks keep draining stdout/stderr while the main task waits on `tokio::time::timeout`.
- **`#[cfg(unix)]` & `unsafe`:** Conditional compilation lets us use Unix-only `process_group(0)` and `libc::killpg` safely; the single `unsafe` block is isolated in a 4-line helper with a `// SAFETY:` comment.
