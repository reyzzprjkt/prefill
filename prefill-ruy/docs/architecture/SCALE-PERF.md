# Scale & Performance

## Why v0.3 Hit 94.0s Avg Duration (and How v2 Beats `pi`, `opencode`, `fx`)

From the v0.3.0 SWE-bench baseline (90% resolved, 11.93M tokens, 5.7% tool errors, 94.0s avg):
1. **Serial friction & extra turns:** Every tool error costs a full LLM round-trip (~3–8s + re-reading cached prefix). Cutting tool errors from 5.7% → <2% via better `edit_file` error hints, line-numbered `read_file`, and strict schema feedback directly cuts both **latency** and **tokens**.
2. **Parallel read-only tool execution:** Multiple `read_file` / `search` / `list_dir` calls in one turn must execute concurrently via `tokio::join!` / `JoinSet`, while mutating calls (`write_file`, `edit_file`, `bash`) execute in deterministic order.
3. **Prompt cache hit rate (>92%):** Keep system prompt + tool schemas byte-identical across turns; never inject dynamic timestamps into the system prompt; place Anthropic `cache_control` breakpoints cleanly on system + tools + rolling conversation tail.
4. **Tiny prompt overhead (<900 tokens on Turn 1):** Concise, sharp tool descriptions and minimal system prompt (beat `ruy` v0.3's 1,080 tok, `pi`'s 1,638 tok, and `opencode`'s 12,488 tok).
5. **Smart tool output budgeting:** Truncate huge `bash`/`search` outputs aggressively (head + tail) so noisy logs don't bloat every subsequent turn's input tokens.

## Hot Paths & Budgets

| Metric | Target (v2) | Measured (v2 `arm64`) | Baseline to Beat |
| --- | --- | --- | --- |
| Release binary size (`arm64`) | ≤ 6.5 MB | **`2.86 MiB`** (`3,001,488 B`) | `ruy` v0.3 (6.7 MB), `fx` (~7.5 MiB), `opencode` (229 MB) |
| Cold start (median) | ≤ 5 ms | **`2.91 ms`** | `ruy` v0.3 (4.4 ms), `opencode` (48.9 ms), `pi` (160.7 ms) |
| Peak RSS (idle / Turn 1) | ≤ 4 MiB | **`1.94 MiB`** | `ruy` v0.3 (2.77 MiB), `opencode` (84.4 MiB), `pi` (118.1 MiB) |
| Turn-1 prompt overhead | ≤ 900 tokens | **≤ 700 tokens** (`≤ 2,800 B`) | `ruy` v0.3 (1,080), `pi` (1,638), `opencode` (12,488) |
| Tool-call error rate | ≤ 2.5% | *(pending live eval run)* | `ruy` v0.3 (5.7%), `pi` (7.4%) |
| SWE-bench Verified resolve rate | ≥ 94% (≥47/50) | *(pending live eval run)* | `pi` (94%), `opencode` (92%), `ruy` v0.3 (90%) |
| SWE-bench avg duration | ≤ 60s | *(pending live eval run)* | `opencode` (54.1s), `pi` (76.8s), `ruy` v0.3 (94.0s) |

## What Breaks at 10x / 100x
- **10x session length (~100 turns / 150k+ tokens):** Naive full-history replay hits context limits and slows TTFT. Mitigation: two-stage compaction (Stage 1: strip old large tool outputs while keeping file paths/summaries; Stage 2: summarize older turns).
- **10x repo size (100k+ files):** Pure-Rust directory walk is slow. Mitigation: prefer `rg` (`ripgrep`) respecting `.gitignore`, with bounded result count.
- **100x output volume (10 MB `bash` log):** Buffering unbounded stdout in RAM spikes RSS. Mitigation: streaming ring-buffer / head+tail cap in `bash.rs` (never allocate unbounded `Vec<u8>`).
