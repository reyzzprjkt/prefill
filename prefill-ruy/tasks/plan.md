# Implementation Plan: core-types (ruy v2)

Source spec: `spec/SPEC-core-types.md`

## Overview
Reset `crates/ruy` into a clean standalone Rust binary crate with minimal dependencies (`serde`, `serde_json`, `thiserror`), compile-time `.unwrap()`/`.expect()` denial outside tests, core domain types, a hand-written CLI parser, and redacted provider config loading.

## Architecture Decisions
- **Standalone binary crate (`src/main.rs` only, no `lib.rs`):** Matches v2 intent and keeps public surface minimal.
- **Temporarily comment out `crates/ruy-evals`** in root `Cargo.toml` while `core-types`..`engine` are built; re-enable and refactor `ruy-evals` to subprocess mode in `headless-cli`.
- **Zero `clap` dependency:** A ~120-line hand-written parser in `cli.rs` keeps release binary size and compile time tiny while being easy to read for beginner Rust.
- **`SecretString(String)` newtype:** Zero runtime cost, guarantees API keys print as `"[REDACTED]"` in `Debug` output.

## Dependency Graph
```text
Task 1 (crate reset + error.rs + main.rs)
   ├── Task 2 (types.rs)
   │      └── Task 3 (cli.rs + wire main.rs)
   │             └── Task 4 (config.rs + SecretString)
```

## Task List

### Phase 1: Foundation
- [ ] Task 1: Reset `crates/ruy` workspace skeleton & `error.rs`
- [ ] Task 2: Implement core domain types (`types.rs`)

### Checkpoint 1: Foundation
- [ ] `./scripts/check.sh fast` passes with zero warnings

### Phase 2: CLI & Config
- [ ] Task 3: Implement CLI argument parser (`cli.rs`) and wire `main.rs`
- [ ] Task 4: Implement provider config & `SecretString` (`config.rs`)

### Checkpoint 2: Complete (`core-types`)
- [ ] `./scripts/check.sh milestone` passes (binary ≤ 6.5 MiB)
- [ ] Baseline binary size & cold start recorded in `CONSTRAINTS.md`
- [ ] Ready for review & commit

## Risks and Mitigations
| Risk | Impact | Mitigation |
| --- | --- | --- |
| Workspace `Cargo.toml` still has unused v0.3 deps (`ratatui`, `crossterm`) | Low | Keep workspace deps trimmed to only what `ruy` v2 actively uses; add `ratatui`/`crossterm` back in Phase 2 |
| `clippy::unwrap_used` lint fires inside tests | Low | Use `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]` in `main.rs` |
