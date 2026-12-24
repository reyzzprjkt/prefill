# Constraints — ruy v2

Last reviewed: 2026-12-24 by @sahil0x01

## Floor (always enforced, blocks every slice)

- No new lint suppressions (`#[allow(...)]`) without a documented row in Exceptions
- No unimplemented stubs (`todo!()`, `unimplemented!()`) in committed code
- No `.unwrap()` or `.expect()` in non-test runtime code (`#[cfg(test)]` is exempt)
- No skipped (`#[ignore]`) or deleted tests without a reason in the commit message
- No secrets in source
- This file does not get weakened to make a change pass

## Enforced with numbers

| Dimension | Rule | Checked by | Runs at |
| --- | --- | --- | --- |
| Formatting | Zero formatting diffs | `cargo fmt --all -- --check` | every slice (≤ 30s) |
| Types & Lint | Zero compiler or clippy warnings | `cargo clippy -p ruy --all-targets -- -D warnings` | every slice (≤ 30s) |
| Unit Tests | 100% pass, zero ignored | `cargo test -p ruy` | every slice (≤ 30s) |
| Architecture | Every `.rs` file in `crates/ruy/src` ≤ 350 lines (no 3,245-line monoliths) | `./scripts/check.sh fast` | every slice (≤ 30s) |
| Floor Guard | Zero `todo!()`, `unimplemented!()`, or unexplained `#[allow(...)]` | `./scripts/check.sh fast` | every slice (≤ 30s) |
| Security: Deps | Zero high/critical advisories | `cargo audit` | milestone / CI |
| Security: Secrets | Zero leaked secrets | `gitleaks dir . --redact --no-banner` | milestone / CI |
| Binary Size | Release `arm64` binary ≤ 6.5 MB (beats v0.3 `6.7 MB`, `fx` `7.5 MiB`) | `./scripts/check.sh milestone` | milestone / Phase 1 gate |
| Cold Start | Median cold start ≤ 5 ms (beats `opencode` `48.9 ms`, `pi` `160.7 ms`) | `hyperfine --warmup 3 './target/release/ruy --version'` | Phase 1 → Phase 2 gate |
| Peak RSS | Idle / Turn-1 RSS ≤ 4 MiB | `/usr/bin/time -l ./target/release/ruy --version` | Phase 1 → Phase 2 gate |
| Turn-1 Overhead | System + tools prompt ≤ 900 tokens (beats v0.3 `1,080`, `pi` `1,638`, `opencode` `12,488`) | `ruy --prompt "Reply with OK" --json` | Phase 1 → Phase 2 gate |
| Tool-Call Errors | ≤ 2.5% tool error rate (beats v0.3 `5.7%`, `pi` `7.4%`) | `ruy-evals` / SWE-bench Verified | Phase 1 → Phase 2 gate |
| Resolve Rate & Speed | SWE-bench Verified ≥ 94% (≥ 47/50) and avg duration ≤ 60s | SWE-bench Verified 50-task suite | Phase 1 → Phase 2 gate |

## Measured Ratchet (recorded as we build — must not regress)

| Metric | First Working v2 Baseline | Direction |
| --- | --- | --- |
| Release binary size (`arm64`) | `2,759,984 bytes` (~2.63 MiB, full Phase 1 stack) | must not grow |
| Cold start (median) | `2.77 ms` (peak RSS `1.98 MiB`, full Phase 1 stack) | must not grow |
| Turn-1 prompt tokens | `≤ 700 tokens` (`≤ 2,800 bytes` system prompt + 6 tool schemas) | must not grow |
| `ruy-evals` pass rate | *(recorded at Slice 5)* | must not fall |
| `ruy-evals` tool error rate | *(recorded at Slice 5)* | must not grow |

## Exceptions

| ID | Rule | Path | Reason | Owner | Expires |
| --- | --- | --- | --- | --- | --- |
| E4 | `dead_code` lint | `crates/ruy/src/engine/{mod,permissions,state}.rs` | Targeted Phase-2 TUI hooks (`run_loop`, `PermissionMode::Interactive`, `UserCommand::{Prompt,Approve,Deny}`) | @sahil0x01 | 2027-02-01 |
