#!/bin/sh
# Zero-dependency POSIX shell verification script for documentation & deployment parity.
# Verifies:
#   - Runtime STRMFLOW_* env vars across src/ (excluding compile-time STRMFLOW_UI_DIST,
#     STRMFLOW_BUILD_COMMIT, and STRMFLOW_BUILD_CHANNEL) plus PUID/PGID from
#     docker-entrypoint.sh appear in USAGE.md, docker-compose.yml, and Dockerfile.
#   - Container volume mount /Media matches across README.md, README.zh-CN.md, README.ja.md,
#     USAGE.md, docker-compose.yml, and Dockerfile.
#   - Dockerfile uses pnpm (with web/pnpm-lock.yaml and --frozen-lockfile) instead of npm install.
#   - README.md, README.zh-CN.md, and README.ja.md do not hardcode -e STRMFLOW_LOG_LEVEL= in docker run.
#   - Version parity across Cargo.toml, web/package.json, USAGE.md, and all three READMEs.
#   - All five release binary platforms appear in USAGE.md and all three READMEs.
#   - CHANGELOG.md follows AGENTS.md style rules (no bold marketing lead-ins or decorative emoji).
#   - .github/workflows/docker.yml excludes hyphenated pre-release tags from :latest,
#     {{major}}.{{minor}}, and STRMFLOW_BUILD_CHANNEL=stable.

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
CARGO_TOML="$ROOT_DIR/Cargo.toml"
WEB_PACKAGE_JSON="$ROOT_DIR/web/package.json"
README_MD="$ROOT_DIR/README.md"
README_ZH_MD="$ROOT_DIR/README.zh-CN.md"
README_JA_MD="$ROOT_DIR/README.ja.md"
USAGE_MD="$ROOT_DIR/USAGE.md"
CHANGELOG_MD="$ROOT_DIR/CHANGELOG.md"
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

for f in \
  "$MAIN_RS" \
  "$ENTRYPOINT_SH" \
  "$CARGO_TOML" \
  "$WEB_PACKAGE_JSON" \
  "$README_MD" \
  "$README_ZH_MD" \
  "$README_JA_MD" \
  "$USAGE_MD" \
  "$CHANGELOG_MD" \
  "$COMPOSE_YML" \
  "$DOCKERFILE" \
  "$DOCKER_WORKFLOW"
do
  if [ ! -f "$f" ]; then
    fail "Required file not found: $f"
  fi
done

if [ "$FAILURES" -gt 0 ]; then
  exit 1
fi

# Verify runtime STRMFLOW_* env vars across src/ (excluding compile-time
# STRMFLOW_UI_DIST, STRMFLOW_BUILD_COMMIT, and STRMFLOW_BUILD_CHANNEL) and
# PUID/PGID from docker-entrypoint.sh appear in USAGE.md, docker-compose.yml,
# and Dockerfile.
RUNTIME_ENV_VARS="$(
  {
    find "$SRC_DIR" -type f -name '*.rs' -exec awk '
      {
        line = $0
        while (match(line, /"STRMFLOW_[A-Z0-9_]+"/)) {
          var = substr(line, RSTART + 1, RLENGTH - 2)
          if (var != "STRMFLOW_UI_DIST" && var != "STRMFLOW_BUILD_COMMIT" && var != "STRMFLOW_BUILD_CHANNEL") {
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

# Verify /Media container volume mount parity across all three READMEs,
# USAGE.md, docker-compose.yml, and Dockerfile.
for readme in "$README_MD" "$README_ZH_MD" "$README_JA_MD"; do
  rel_readme="${readme#"$ROOT_DIR/"}"
  if grep -Eq -- '-v[[:space:]]+[^[:space:]]+:/Media([[:space:]\\]|$)' "$readme"; then
    pass "$rel_readme mounts /Media volume"
  else
    fail "$rel_readme is missing a :/Media volume mount"
  fi
done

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

# Verify Dockerfile uses pnpm (not npm install) with web/pnpm-lock.yaml.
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

# Verify none of the three READMEs hardcode -e STRMFLOW_LOG_LEVEL= in docker run.
for readme in "$README_MD" "$README_ZH_MD" "$README_JA_MD"; do
  rel_readme="${readme#"$ROOT_DIR/"}"
  if grep -Eq -- '-e[[:space:]]+STRMFLOW_LOG_LEVEL=' "$readme"; then
    fail "$rel_readme hardcodes -e STRMFLOW_LOG_LEVEL= in docker run (overrides persisted SQLite log settings)"
  else
    pass "$rel_readme does not hardcode -e STRMFLOW_LOG_LEVEL= in docker run"
  fi
done

# Verify version parity across Cargo.toml, web/package.json, USAGE.md, and all three READMEs.
CARGO_VERSION="$(
  awk '
    /^\[package\]/ { in_pkg = 1; next }
    /^\[/ { in_pkg = 0 }
    in_pkg && /^[[:space:]]*version[[:space:]]*=[[:space:]]*"[^"]+"/ {
      line = $0
      sub(/^[^"]*"/, "", line)
      sub(/".*$/, "", line)
      print line
      exit
    }
  ' "$CARGO_TOML"
)"

WEB_VERSION="$(
  awk '
    /"version"[[:space:]]*:[[:space:]]*"[^"]+"/ {
      line = $0
      sub(/^.*"version"[[:space:]]*:[[:space:]]*"/, "", line)
      sub(/".*$/, "", line)
      print line
      exit
    }
  ' "$WEB_PACKAGE_JSON"
)"

if [ -z "$CARGO_VERSION" ]; then
  fail "Could not extract package version from Cargo.toml"
elif [ -z "$WEB_VERSION" ]; then
  fail "Could not extract version from web/package.json"
elif [ "$CARGO_VERSION" != "$WEB_VERSION" ]; then
  fail "Version mismatch between Cargo.toml ($CARGO_VERSION) and web/package.json ($WEB_VERSION)"
else
  pass "Cargo.toml and web/package.json match version $CARGO_VERSION"

  MAJOR_MINOR="${CARGO_VERSION%.*}"
  MAJOR_MINOR_RE="$(printf '%s\n' "$MAJOR_MINOR" | sed 's/\./\\./g')"

  if grep -Fq -- "$CARGO_VERSION" "$USAGE_MD" && grep -Eq -- ":${MAJOR_MINOR_RE}([^0-9.]|\$)" "$USAGE_MD"; then
    pass "USAGE.md references version $CARGO_VERSION and :$MAJOR_MINOR"
  else
    fail "USAGE.md must reference current version $CARGO_VERSION and container tag :$MAJOR_MINOR"
  fi

  for readme in "$README_MD" "$README_ZH_MD" "$README_JA_MD"; do
    rel_readme="${readme#"$ROOT_DIR/"}"
    if grep -Fq -- ":$CARGO_VERSION" "$readme" && grep -Eq -- ":${MAJOR_MINOR_RE}([^0-9.]|\$)" "$readme"; then
      pass "$rel_readme documents container tags :$CARGO_VERSION and :$MAJOR_MINOR"
    else
      fail "$rel_readme is missing container tag :$CARGO_VERSION or :$MAJOR_MINOR"
    fi
  done
fi

# Verify all five release binary platforms appear across USAGE.md and all three READMEs.
for doc in "$README_MD" "$README_ZH_MD" "$README_JA_MD" "$USAGE_MD"; do
  rel_doc="${doc#"$ROOT_DIR/"}"
  missing_platforms=""
  for platform in linux-amd64 linux-arm64 windows-amd64 macos-arm64 macos-amd64; do
    if ! grep -Fq -- "$platform" "$doc"; then
      if [ -z "$missing_platforms" ]; then
        missing_platforms="$platform"
      else
        missing_platforms="$missing_platforms, $platform"
      fi
    fi
  done
  if [ -z "$missing_platforms" ]; then
    pass "$rel_doc documents all 5 release binary platforms"
  else
    fail "$rel_doc is missing release binary platform(s): $missing_platforms"
  fi
done

# Verify CHANGELOG.md follows AGENTS.md style rules (no bold marketing lead-ins
# on list items and no decorative emoji).
BOLD_LEADINS="$(grep -En -- '^[[:space:]]*-[[:space:]]+\*\*[^*]+\*\*' "$CHANGELOG_MD" || true)"
if [ -n "$BOLD_LEADINS" ]; then
  fail "CHANGELOG.md contains bold marketing lead-ins (forbidden by AGENTS.md): $BOLD_LEADINS"
else
  pass "CHANGELOG.md has no bold marketing lead-ins"
fi

EMOJI_LINES="$(
  LC_ALL=C awk '
    /\360\237|\342[\230-\236]|\357\270\217/ {
      printf "%d:%s\n", NR, $0
    }
  ' "$CHANGELOG_MD"
)"
if [ -n "$EMOJI_LINES" ]; then
  fail "CHANGELOG.md contains decorative emoji (forbidden by AGENTS.md): $EMOJI_LINES"
else
  pass "CHANGELOG.md has no decorative emoji"
fi

# Verify .github/workflows/docker.yml excludes hyphenated pre-release tags
# from :latest, {{major}}.{{minor}}, and STRMFLOW_BUILD_CHANNEL=stable.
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
