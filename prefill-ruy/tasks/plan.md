# Implementation Plan: engine (ruy v2)

Source spec: `spec/SPEC-engine.md`
Status: **Completed** (69/69 tests passing, `./scripts/check.sh milestone` green)

## Task List

- [x] Task 1: Implement `metrics.rs` and `session.rs` (JSONL store + telemetry)
- [x] Task 2: Implement `engine/state.rs`, `engine/prompt.rs`, and `engine/permissions.rs`
- [x] Task 3: Implement `engine/budget.rs` and `engine/compaction.rs`
- [x] Task 4: Implement `engine/mod.rs`, `engine/turn.rs`, and `engine/tests.rs` (end-to-end `MockProvider` + `ToolRunner` tests)
- [x] Checkpoint: `./scripts/check.sh milestone` passes (69/69 tests) + `docs/guide/engine.md` written
