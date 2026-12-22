#!/usr/bin/env bash
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "==> [1/4] Checking, Testing & Building StrmFlow SaaS Web UI..."
cd "$ROOT_DIR/web"
if command -v corepack >/dev/null 2>&1; then
  corepack enable >/dev/null 2>&1 || true
  corepack prepare pnpm@10.12.1 --activate >/dev/null 2>&1 || true
fi
pnpm install --frozen-lockfile
pnpm run lint
pnpm run format:check
pnpm run build
pnpm run typecheck:test
pnpm run test:coverage

echo "==> [2/4] Running Documentation & Script Self-Tests..."
cd "$ROOT_DIR"
sh scripts/check-docs-drift.sh
sh scripts/check-conventional-commit.sh --self-test
sh scripts/check-comment-style.sh --self-test

echo "==> [3/4] Running Rust Formatting, Clippy & Unit Tests..."
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked

echo "==> [4/4] Building Single-File Embedded Release Binary..."
cargo build --release --locked

echo "Build Complete! Binary: $ROOT_DIR/target/release/strmflow"
echo "Run with: ./target/release/strmflow --listen 0.0.0.0:8686 --data-dir ./data"
