#!/bin/sh
# Zero-dependency POSIX shell verification script for documentation & deployment parity.
# Checks:
#   1. Every STRMFLOW_* CLI env var in src/main.rs appears in USAGE.md, docker-compose.yml, and Dockerfile.
#   2. Container volume mount /Media matches across README.md, USAGE.md, docker-compose.yml, and Dockerfile.
#   3. Dockerfile uses pnpm (with web/pnpm-lock.yaml and --frozen-lockfile) instead of npm install.

set -eu

if [ $# -ge 1 ]; then
  ROOT_DIR="$1"
else
  SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
  ROOT_DIR="$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)"
fi

MAIN_RS="$ROOT_DIR/src/main.rs"
README_MD="$ROOT_DIR/README.md"
USAGE_MD="$ROOT_DIR/USAGE.md"
COMPOSE_YML="$ROOT_DIR/docker-compose.yml"
DOCKERFILE="$ROOT_DIR/Dockerfile"

FAILURES=0

fail() {
  printf '[FAIL] %s\n' "$1" >&2
  FAILURES=$((FAILURES + 1))
}

pass() {
  printf '[OK]   %s\n' "$1"
}

for f in "$MAIN_RS" "$README_MD" "$USAGE_MD" "$COMPOSE_YML" "$DOCKERFILE"; do
  if [ ! -f "$f" ]; then
    fail "Required file not found: $f"
  fi
done

if [ "$FAILURES" -gt 0 ]; then
  exit 1
fi

# -----------------------------------------------------------------------------
# Check 1: CLI env vars from src/main.rs appear in USAGE.md, docker-compose.yml, Dockerfile
# -----------------------------------------------------------------------------
CLI_ENV_VARS="$(
  awk '
    /env[[:space:]]*=[[:space:]]*"STRMFLOW_[A-Z0-9_]+"/ {
      line = $0
      sub(/.*env[[:space:]]*=[[:space:]]*"/, "", line)
      sub(/".*/, "", line)
      print line
    }
  ' "$MAIN_RS" | sort -u
)"

if [ -z "$CLI_ENV_VARS" ]; then
  fail "No STRMFLOW_* CLI env vars found in $MAIN_RS"
else
  for var in $CLI_ENV_VARS; do
    for target in "$USAGE_MD" "$COMPOSE_YML" "$DOCKERFILE"; do
      rel_target="${target#"$ROOT_DIR/"}"
      if grep -q -- "$var" "$target"; then
        pass "CLI env var $var documented/configured in $rel_target"
      else
        fail "CLI env var $var (from src/main.rs) is missing in $rel_target"
      fi
    done
  done
fi

# -----------------------------------------------------------------------------
# Check 2: /Media container volume mount parity across README.md, USAGE.md, docker-compose.yml, Dockerfile
# -----------------------------------------------------------------------------
if grep -Eq -- '-v[[:space:]]+[^[:space:]]+:/Media([[:space:]\\]|$)' "$README_MD"; then
  pass "README.md mounts /Media volume"
else
  fail "README.md is missing a :/Media volume mount"
fi

if grep -Eq -- ':/Media([[:space:]]|$)' "$USAGE_MD"; then
  pass "USAGE.md mounts /Media volume"
else
  fail "USAGE.md is missing a :/Media volume mount"
fi

if grep -Eq -- ':/Media/strm([[:space:]]|$)' "$USAGE_MD"; then
  fail "USAGE.md still mounts drifted :/Media/strm volume instead of :/Media"
fi

if grep -Eq -- ':/Media([[:space:]]|$)' "$COMPOSE_YML"; then
  pass "docker-compose.yml mounts /Media volume"
else
  fail "docker-compose.yml is missing a :/Media volume mount"
fi

if grep -Eq -- ':/Media/strm([[:space:]]|$)' "$COMPOSE_YML"; then
  fail "docker-compose.yml mounts drifted :/Media/strm volume instead of :/Media"
fi

if grep -Eq -- 'VOLUME[[:space:]]+\[.*"/Media".*\]' "$DOCKERFILE"; then
  pass "Dockerfile declares /Media VOLUME"
else
  fail "Dockerfile is missing /Media in VOLUME directive"
fi

# -----------------------------------------------------------------------------
# Check 3: Dockerfile uses pnpm (not npm install) with web/pnpm-lock.yaml
# -----------------------------------------------------------------------------
if grep -Eq -- '(^|[^[:alnum:]_.-])npm[[:space:]]+(install|ci)([[:space:]]|$)' "$DOCKERFILE"; then
  fail "Dockerfile uses npm install/ci instead of pnpm"
else
  pass "Dockerfile does not use npm install/ci"
fi

if grep -q -- 'web/pnpm-lock.yaml' "$DOCKERFILE" && grep -q -- 'pnpm install --frozen-lockfile' "$DOCKERFILE"; then
  pass "Dockerfile copies web/pnpm-lock.yaml and runs pnpm install --frozen-lockfile"
else
  fail "Dockerfile must copy web/pnpm-lock.yaml and run pnpm install --frozen-lockfile"
fi

if [ "$FAILURES" -gt 0 ]; then
  printf '\nDocumentation drift check failed with %d error(s).\n' "$FAILURES" >&2
  exit 1
fi

printf '\nAll documentation and deployment parity checks passed.\n'
exit 0
