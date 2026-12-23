#!/usr/bin/env bash
set -euo pipefail

MODE="${1:-fast}"
MAX_LINES=350
MAX_BIN_BYTES=6815744 # 6.5 MiB

echo "==> [1/4] Formatting check"
cargo fmt --all -- --check

echo "==> [2/4] Clippy lints (-D warnings)"
cargo clippy -p ruy --all-targets -- -D warnings

echo "==> [3/4] Unit tests"
cargo test -p ruy

echo "==> [4/4] Architecture & Floor checks (crates/ruy/src)"
if [ -d "crates/ruy/src" ]; then
  while IFS= read -r file; do
    lines=$(wc -l < "$file" | tr -d ' ')
    if [ "$lines" -gt "$MAX_LINES" ]; then
      echo "FAIL: $file has $lines lines (limit: $MAX_LINES)"
      exit 1
    fi
  done < <(find crates/ruy/src -name '*.rs')

  if grep -rnE '\b(todo!|unimplemented!)\s*\(' crates/ruy/src; then
    echo "FAIL: found todo!() or unimplemented!() stub in crates/ruy/src"
    exit 1
  fi
fi

if [ "$MODE" = "milestone" ]; then
  echo "==> [Milestone] Release build & binary size check"
  cargo build --release -p ruy
  bin_bytes=$(stat -f%z target/release/ruy)
  echo "Release binary size: ${bin_bytes} bytes (limit: ${MAX_BIN_BYTES})"
  if [ "$bin_bytes" -gt "$MAX_BIN_BYTES" ]; then
    echo "FAIL: binary size exceeds 6.5 MiB budget"
    exit 1
  fi

  if command -v cargo-audit >/dev/null 2>&1; then
    echo "==> [Milestone] cargo audit"
    cargo audit
  else
    echo "NOTE: cargo-audit not installed (install with: cargo install cargo-audit)"
  fi

  if command -v gitleaks >/dev/null 2>&1; then
    echo "==> [Milestone] gitleaks"
    gitleaks dir . --redact --no-banner
  else
    echo "NOTE: gitleaks not installed (install with: brew install gitleaks)"
  fi
fi

echo "ALL CHECKS PASSED ($MODE)"
