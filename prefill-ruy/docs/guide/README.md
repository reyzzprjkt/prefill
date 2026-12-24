# ruy v2 Codebase Guide

Welcome! This folder contains plain-English, beginner-friendly walkthroughs of every module in `crates/ruy/src/`. Each guide explains **what every file does**, **how data flows through it**, **why we designed it that way**, and **the Rust concepts used**.

## Modules Built So Far

| # | Module | Status | Guide |
| --- | --- | --- | --- |
| 1 | `core-types` | Shipped (12 tests) | [core-types.md](./core-types.md) |
| 2 | `tools` | Shipped (26 tests) | [tools.md](./tools.md) |
| 3 | `providers` | Shipped (14 tests) | [providers.md](./providers.md) |
| 4 | `engine` | Shipped (17 tests) | [engine.md](./engine.md) |
| 5 | `headless-cli` | Shipped (Phase 1 Core complete!) | [headless-cli.md](./headless-cli.md) |
| 6 | `tui` | Phase 2 (after benchmark gate) | *(coming after Phase 1 benchmarks)* |

## Related Architecture Docs
- [docs/intent/ruy-v2.md](../intent/ruy-v2.md) — Goals, non-goals, and benchmark targets
- [docs/architecture/MAP.md](../architecture/MAP.md) — System architecture overview
- [CONSTRAINTS.md](../../CONSTRAINTS.md) — Quality contract (≤ 350 lines/file, zero `.unwrap()` in runtime code, binary ≤ 6.5 MiB)
