# Implementation Plan: headless-cli (ruy v2)

Source spec: `spec/SPEC-headless-cli.md`
Status: **Completed** (74/74 workspace tests passing, 2.63 MiB binary, 2.77 ms cold start, 1.98 MiB RSS)

## Task List

- [x] Task 1: Add `"signal"` feature to `tokio` in `Cargo.toml` and `--session <PATH>` to `cli.rs`
- [x] Task 2: Implement `crates/ruy/src/headless.rs` + `headless_tests.rs` and wire `main.rs`
- [x] Task 3: Remove `dead_code` exceptions `E1`–`E3`, `E5`–`E6` and narrow `E4` to Phase-2 TUI hooks
- [x] Task 4: Re-enable and refactor `crates/ruy-evals` to pure subprocess mode
- [x] Checkpoint: `./scripts/check.sh milestone` + `cargo test --workspace` + updated `CONSTRAINTS.md` & `docs/guide/headless-cli.md`
