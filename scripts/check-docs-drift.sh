#!/bin/sh
# Zero-dependency POSIX shell verification script for documentation & deployment parity.
# Checks:
#   1. Every runtime STRMFLOW_* env var across src/ (excluding compile-time STRMFLOW_UI_DIST)
#      plus PUID/PGID from docker-entrypoint.sh appears in USAGE.md, docker-compose.yml, and Dockerfile.
#   2. Container volume mount /Media matches across README.md, USAGE.md, docker-compose.yml, and Dockerfile.
#   3. Dockerfile uses pnpm (with web/pnpm-lock.yaml and --frozen-lockfile) instead of npm install.
#   4. README.md does not hardcode -e STRMFLOW_LOG_LEVEL= in docker run.
#   5. .github/workflows/docker.yml excludes hyphenated pre-release tags from :latest,
#      {{major}}.{{minor}}, and STRMFLOW_BUILD_CHANNEL=stable.

set -eu

if [ $# -ge 1 ]; then
  ROOT_DIR="$1"
else
  SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
  ROOT_DIR="$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)"
fi

SRC_DIR="$ROOT_DIR/src"
MAIN_RS="$ROOT_DIR/src/main.rs"
ENTRYPOINT_SH="$ROOT_DIR/docker-entrypoint.sh"
README_MD="$ROOT_DIR/README.md"
USAGE_MD="$ROOT_DIR/USAGE.md"
COMPOSE_YML="$ROOT_DIR/docker-compose.yml"
DOCKERFILE="$ROOT_DIR/Dockerfile"
DOCKER_WORKFLOW="$ROOT_DIR/.github/workflows/docker.yml"

FAILURES=0

fail() {
  printf '[FAIL] %s\n' "$1" >&2
  FAILURES=$((FAILURES + 1))
}

pass() {
  printf '[OK]   %s\n' "$1"
}

if [ ! -d "$SRC_DIR" ]; then
  fail "Required directory not found: $SRC_DIR"
fi

for f in "$MAIN_RS" "$ENTRYPOINT_SH" "$README_MD" "$USAGE_MD" "$COMPOSE_YML" "$DOCKERFILE" "$DOCKER_WORKFLOW"; do
  if [ ! -f "$f" ]; then
    fail "Required file not found: $f"
  fi
done

if [ "$FAILURES" -gt 0 ]; then
  exit 1
fi

# -----------------------------------------------------------------------------
# Check 1: Runtime STRMFLOW_* env vars across src/ (excluding compile-time
#          STRMFLOW_UI_DIST) and PUID/PGID from docker-entrypoint.sh appear in
#          USAGE.md, docker-compose.yml, and Dockerfile
# -----------------------------------------------------------------------------
RUNTIME_ENV_VARS="$(
  {
    find "$SRC_DIR" -type f -name '*.rs' -exec awk '
      {
        line = $0
        while (match(line, /"STRMFLOW_[A-Z0-9_]+"/)) {
          var = substr(line, RSTART + 1, RLENGTH - 2)
          if (var != "STRMFLOW_UI_DIST") {
            print var
          }
          line = substr(line, RSTART + RLENGTH)
        }
      }
    ' {} +
    awk '
      {
        line = $0
        while (match(line, /\$\{(PUID|PGID)(:-|})/)) {
          token = substr(line, RSTART + 2, RLENGTH - 2)
          sub(/[^A-Z].*/, "", token)
          print token
          line = substr(line, RSTART + RLENGTH)
        }
      }
    ' "$ENTRYPOINT_SH"
  } | sort -u
)"

if [ -z "$RUNTIME_ENV_VARS" ]; then
  fail "No runtime STRMFLOW_* or PUID/PGID env vars found in $SRC_DIR / $ENTRYPOINT_SH"
else
  for var in $RUNTIME_ENV_VARS; do
    for target in "$USAGE_MD" "$COMPOSE_YML" "$DOCKERFILE"; do
      rel_target="${target#"$ROOT_DIR/"}"
      if grep -q -- "$var" "$target"; then
        pass "Runtime env var $var documented/configured in $rel_target"
      else
        fail "Runtime env var $var is missing in $rel_target"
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

# -----------------------------------------------------------------------------
# Check 4: README.md must not hardcode -e STRMFLOW_LOG_LEVEL= in docker run
# -----------------------------------------------------------------------------
if grep -Eq -- '-e[[:space:]]+STRMFLOW_LOG_LEVEL=' "$README_MD"; then
  fail "README.md hardcodes -e STRMFLOW_LOG_LEVEL= in docker run (overrides persisted SQLite log settings)"
else
  pass "README.md does not hardcode -e STRMFLOW_LOG_LEVEL= in docker run"
fi

# -----------------------------------------------------------------------------
# Check 5: .github/workflows/docker.yml excludes hyphenated pre-release tags
#          from :latest, {{major}}.{{minor}}, and STRMFLOW_BUILD_CHANNEL=stable
# -----------------------------------------------------------------------------
METADATA_STEPS="$(grep -Ec -- '^[[:space:]]*uses:[[:space:]]*docker/metadata-action@v6([[:space:]]|$)' "$DOCKER_WORKFLOW" || true)"
GUARDED_LATEST="$(grep -Ec -- "^[[:space:]]*latest=\\\$\\{\\{[[:space:]]*startsWith\\(github\\.ref,[[:space:]]*'refs/tags/v'\\)[[:space:]]*&&[[:space:]]*!contains\\(github\\.ref_name,[[:space:]]*'-'\\)[[:space:]]*\\}\\}[[:space:]]*$" "$DOCKER_WORKFLOW" || true)"
GUARDED_MINOR="$(grep -Ec -- "^[[:space:]]*type=semver,pattern=\\{\\{major\\}\\}\\.\\{\\{minor\\}\\},enable=\\\$\\{\\{[[:space:]]*!contains\\(github\\.ref_name,[[:space:]]*'-'\\)[[:space:]]*\\}\\}[[:space:]]*$" "$DOCKER_WORKFLOW" || true)"
CHANNEL_ARGS="$(grep -Ec -- '^[[:space:]]*STRMFLOW_BUILD_CHANNEL=' "$DOCKER_WORKFLOW" || true)"
GUARDED_CHANNEL="$(grep -Ec -- "^[[:space:]]*STRMFLOW_BUILD_CHANNEL=\\\$\\{\\{.*contains\\(github\\.ref_name,[[:space:]]*'-'\\).*&&[[:space:]]*'dev'[[:space:]]*\\|\\|[[:space:]]*'stable'[[:space:]]*\\}\\}[[:space:]]*$" "$DOCKER_WORKFLOW" || true)"

if [ "$METADATA_STEPS" -ge 3 ] && [ "$GUARDED_LATEST" -eq "$METADATA_STEPS" ]; then
  pass ".github/workflows/docker.yml guards latest tag against hyphenated pre-releases in all $METADATA_STEPS metadata steps"
else
  fail ".github/workflows/docker.yml must guard latest with !contains(github.ref_name, '-') in all docker/metadata-action@v6 steps (found $GUARDED_LATEST/$METADATA_STEPS, expected >=3)"
fi

if [ "$METADATA_STEPS" -ge 3 ] && [ "$GUARDED_MINOR" -eq "$METADATA_STEPS" ]; then
  pass ".github/workflows/docker.yml guards {{major}}.{{minor}} tag against hyphenated pre-releases in all $METADATA_STEPS metadata steps"
else
  fail ".github/workflows/docker.yml must guard type=semver,pattern={{major}}.{{minor}} with enable=\${{ !contains(github.ref_name, '-') }} in all docker/metadata-action@v6 steps (found $GUARDED_MINOR/$METADATA_STEPS, expected >=3)"
fi

if [ "$CHANNEL_ARGS" -ge 3 ] && [ "$GUARDED_CHANNEL" -eq "$CHANNEL_ARGS" ]; then
  pass ".github/workflows/docker.yml maps hyphenated pre-release tags to STRMFLOW_BUILD_CHANNEL=dev in all $CHANNEL_ARGS build-args"
else
  fail ".github/workflows/docker.yml must set STRMFLOW_BUILD_CHANNEL to dev for hyphenated pre-release tags in all build-args (found $GUARDED_CHANNEL/$CHANNEL_ARGS, expected >=3)"
fi

if [ "$FAILURES" -gt 0 ]; then
  printf '\nDocumentation drift check failed with %d error(s).\n' "$FAILURES" >&2
  exit 1
fi

printf '\nAll documentation and deployment parity checks passed.\n'
exit 0
