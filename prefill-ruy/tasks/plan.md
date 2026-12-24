# Implementation Plan: tui (ruy v2 — Phase 2)

Source spec: `spec/SPEC-tui.md`
Status: **Completed** (83/83 workspace tests passing, 2.86 MiB binary, 2.91 ms cold start, 1.94 MiB RSS, 0 `#[allow(...)]` suppressions)

## Task List

- [x] Task 1: Add `ratatui` (`0.29`, `crossterm`) and `crossterm` (`0.28`) deps
- [x] Task 2: Implement `tui/markdown.rs`, `tui/app.rs`, `tui/app_events.rs`, `tui/app_tests.rs`
- [x] Task 3: Implement `tui/render.rs` (with `TestBackend` tests) and `tui/mod.rs` (`TerminalGuard` + event loop)
- [x] Task 4: Wire `main.rs` and remove last `dead_code` exception (`E4` — 0 exceptions remain)
- [x] Checkpoint: `./scripts/check.sh milestone` + `cargo test --workspace` + updated `CONSTRAINTS.md`, `LLD.md`, & `docs/guide/tui.md`
