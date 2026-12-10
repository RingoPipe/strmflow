#!/usr/bin/env bash
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "==> [1/3] Building & Testing StrmFlow SaaS Web UI..."
cd "$ROOT_DIR/web"
corepack enable >/dev/null 2>&1 || true
pnpm install --frozen-lockfile
pnpm run lint
pnpm run format:check
pnpm run build
pnpm run typecheck:test
pnpm test

echo "==> [2/3] Running Rust Unit Tests..."
cd "$ROOT_DIR"
cargo test --locked

echo "==> [3/3] Building Single-File Embedded Release Binary..."
cargo build --release --locked

echo "Build Complete! Binary: $ROOT_DIR/target/release/strmflow"
echo "Run with: ./target/release/strmflow --listen 0.0.0.0:8686 --data-dir ./data"
