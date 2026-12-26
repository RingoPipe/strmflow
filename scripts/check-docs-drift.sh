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
#   - Docker Compose logging rotation driver & options match USAGE.md and all three READMEs.
#   - Prometheus strmflow_* metrics from src/metrics/ and observability tokens
#     (strmflow_log_*, X-Request-Id, dropped_log_events, disk_log_write_errors) appear in docs.
#   - /app/logs is documented whenever docker-entrypoint.sh manages /app/logs.
#   - CI Checks jobs from .github/workflows/ci-checks.yml appear in CONTRIBUTING.md, and
#     frontend test:coverage / test:e2e scripts appear in USAGE.md and all three READMEs.
#
# Usage:
#   scripts/check-docs-drift.sh [root_dir]
#   scripts/check-docs-drift.sh --self-test

set -eu

print_usage() {
  cat >&2 <<'EOF'
Usage:
  check-docs-drift.sh [root_dir]
  check-docs-drift.sh --self-test
EOF
}

FAILURES=0

fail() {
  printf '[FAIL] %s\n' "$1" >&2
  FAILURES=$((FAILURES + 1))
}

pass() {
  printf '[OK]   %s\n' "$1"
}

run_checks() {
  ROOT_DIR="$1"
  FAILURES=0

  if [ ! -d "$ROOT_DIR" ]; then
    fail "Target root directory not found: $ROOT_DIR"
    return 1
  fi
  ROOT_DIR="$(CDPATH= cd -- "$ROOT_DIR" && pwd)"

  SRC_DIR="$ROOT_DIR/src"
  MAIN_RS="$ROOT_DIR/src/main.rs"
  METRICS_DIR="$ROOT_DIR/src/metrics"
  METRICS_RS="$ROOT_DIR/src/metrics.rs"
  ENTRYPOINT_SH="$ROOT_DIR/docker-entrypoint.sh"
  CARGO_TOML="$ROOT_DIR/Cargo.toml"
  WEB_PACKAGE_JSON="$ROOT_DIR/web/package.json"
  README_MD="$ROOT_DIR/README.md"
  README_ZH_MD="$ROOT_DIR/README.zh-CN.md"
  README_JA_MD="$ROOT_DIR/README.ja.md"
  USAGE_MD="$ROOT_DIR/USAGE.md"
  CONTRIBUTING_MD="$ROOT_DIR/CONTRIBUTING.md"
  CHANGELOG_MD="$ROOT_DIR/CHANGELOG.md"
  COMPOSE_YML="$ROOT_DIR/docker-compose.yml"
  DOCKERFILE="$ROOT_DIR/Dockerfile"
  DOCKER_WORKFLOW="$ROOT_DIR/.github/workflows/docker.yml"
  CI_CHECKS_WORKFLOW="$ROOT_DIR/.github/workflows/ci-checks.yml"

  if [ ! -d "$SRC_DIR" ]; then
    fail "Required directory not found: $SRC_DIR"
  fi

  if [ ! -d "$METRICS_DIR" ] && [ ! -f "$METRICS_RS" ]; then
    fail "Required metrics source not found: $METRICS_DIR or $METRICS_RS"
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
    "$CONTRIBUTING_MD" \
    "$CHANGELOG_MD" \
    "$COMPOSE_YML" \
    "$DOCKERFILE" \
    "$DOCKER_WORKFLOW" \
    "$CI_CHECKS_WORKFLOW"
  do
    if [ ! -f "$f" ]; then
      fail "Required file not found: $f"
    fi
  done

  if [ "$FAILURES" -gt 0 ]; then
    return 1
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

  if [ "$CHANNEL_ARGS" -ge 1 ] && [ "$GUARDED_CHANNEL" -eq "$CHANNEL_ARGS" ]; then
    pass ".github/workflows/docker.yml maps hyphenated pre-release tags to STRMFLOW_BUILD_CHANNEL=dev in all $CHANNEL_ARGS build-args"
  else
    fail ".github/workflows/docker.yml must set STRMFLOW_BUILD_CHANNEL to dev for hyphenated pre-release tags in all build-args (found $GUARDED_CHANNEL/$CHANNEL_ARGS, expected >=1)"
  fi

  # Verify Docker Compose logging rotation driver and options match USAGE.md and all three READMEs.
  COMPOSE_LOG_SETTINGS="$(
    awk '
      function ltrim_len(s,    t) {
        t = s
        sub(/^[[:space:]]*/, "", t)
        return length(s) - length(t)
      }
      function strip_quotes(s) {
        sub(/^[[:space:]]+/, "", s)
        sub(/[[:space:]]+$/, "", s)
        sub(/^"/, "", s)
        sub(/"$/, "", s)
        sub(/^'\''/, "", s)
        sub(/'\''$/, "", s)
        return s
      }
      {
        line = $0
        sub(/\r$/, "", line)
        trimmed = line
        sub(/^[[:space:]]+/, "", trimmed)
        if (trimmed == "" || substr(trimmed, 1, 1) == "#") {
          next
        }
        indent = ltrim_len(line)
        if (!in_logging) {
          if (trimmed ~ /^logging:[[:space:]]*$/) {
            in_logging = 1
            log_indent = indent
            in_options = 0
          }
          next
        }
        if (indent <= log_indent) {
          in_logging = 0
          in_options = 0
          next
        }
        if (in_options && indent <= opt_indent) {
          in_options = 0
        }
        if (!in_options && trimmed ~ /^driver:[[:space:]]*/) {
          val = trimmed
          sub(/^driver:[[:space:]]*/, "", val)
          val = strip_quotes(val)
          if (val != "") {
            print "driver=" val
          }
        } else if (!in_options && trimmed ~ /^options:[[:space:]]*$/) {
          in_options = 1
          opt_indent = indent
        } else if (in_options && index(trimmed, ":") > 1) {
          colon = index(trimmed, ":")
          key = substr(trimmed, 1, colon - 1)
          val = strip_quotes(substr(trimmed, colon + 1))
          if (key != "" && val != "") {
            print "option=" key "=" val
          }
        }
      }
    ' "$COMPOSE_YML"
  )"

  if [ -z "$COMPOSE_LOG_SETTINGS" ]; then
    fail "Could not extract logging driver/options from docker-compose.yml"
  else
    for doc in "$USAGE_MD" "$README_MD" "$README_ZH_MD" "$README_JA_MD"; do
      rel_doc="${doc#"$ROOT_DIR/"}"
      missing_log_items=""
      old_ifs="$IFS"
      IFS='
'
      set -f
      for entry in $COMPOSE_LOG_SETTINGS; do
        case "$entry" in
          driver=*)
            driver_val="${entry#driver=}"
            if ! grep -Eq -- "driver:[[:space:]]*['\"]?${driver_val}['\"]?([[:space:]]|$)" "$doc"; then
              missing_log_items="${missing_log_items:+$missing_log_items, }driver: $driver_val"
            fi
            ;;
          option=*)
            opt_pair="${entry#option=}"
            opt_key="${opt_pair%%=*}"
            opt_val="${opt_pair#*=}"
            if ! grep -Eq -- "${opt_key}:[[:space:]]*['\"]?${opt_val}['\"]?([[:space:]]|$)" "$doc"; then
              missing_log_items="${missing_log_items:+$missing_log_items, }${opt_key}: \"${opt_val}\""
            fi
            ;;
        esac
      done
      set +f
      IFS="$old_ifs"
      if [ -z "$missing_log_items" ]; then
        pass "$rel_doc matches docker-compose.yml logging rotation settings"
      else
        fail "$rel_doc is missing docker-compose.yml logging rotation setting(s): $missing_log_items"
      fi
    done
  fi

  # Verify every strmflow_* metric registered in src/metrics/ has its exact name or
  # family prefix (strmflow_<family>_*) documented in USAGE.md, and observability tokens
  # appear in USAGE.md and all three READMEs.
  if [ -d "$METRICS_DIR" ]; then
    METRICS_LABEL="src/metrics/"
    REGISTERED_METRICS="$(
      find "$METRICS_DIR" -type f -name '*.rs' -exec awk '
        FNR == 1 { in_desc = 0 }
        {
          line = $0
          if (line ~ /describe_(counter|gauge|histogram)!/) {
            in_desc = 1
          }
          if (in_desc) {
            if (match(line, /"strmflow_[a-z0-9_]+"/)) {
              print substr(line, RSTART + 1, RLENGTH - 2)
              in_desc = 0
            } else if (line ~ /\);/) {
              in_desc = 0
            }
          }
        }
      ' {} + | sort -u
    )"
  else
    METRICS_LABEL="src/metrics.rs"
    REGISTERED_METRICS="$(
      awk '
        {
          line = $0
          if (line ~ /describe_(counter|gauge|histogram)!/) {
            in_desc = 1
          }
          if (in_desc) {
            if (match(line, /"strmflow_[a-z0-9_]+"/)) {
              print substr(line, RSTART + 1, RLENGTH - 2)
              in_desc = 0
            } else if (line ~ /\);/) {
              in_desc = 0
            }
          }
        }
      ' "$METRICS_RS" | sort -u
    )"
  fi

  if [ -z "$REGISTERED_METRICS" ]; then
    fail "No strmflow_* metrics found in $METRICS_LABEL"
  else
    missing_metrics=""
    for metric in $REGISTERED_METRICS; do
      prefix="$(printf '%s\n' "$metric" | awk -F'_' '{print $1 "_" $2 "_"}')"
      if ! grep -Fq -- "$metric" "$USAGE_MD" && ! grep -Fq -- "${prefix}*" "$USAGE_MD"; then
        if [ -z "$missing_metrics" ]; then
          missing_metrics="$metric (or ${prefix}*)"
        else
          missing_metrics="$missing_metrics, $metric (or ${prefix}*)"
        fi
      fi
    done
    if [ -z "$missing_metrics" ]; then
      pass "USAGE.md covers all registered strmflow_* metrics from $METRICS_LABEL"
    else
      fail "USAGE.md is missing registered Prometheus metric(s): $missing_metrics"
    fi
  fi

  for doc in "$USAGE_MD" "$README_MD" "$README_ZH_MD" "$README_JA_MD"; do
    rel_doc="${doc#"$ROOT_DIR/"}"
    missing_obs=""
    for token in \
      strmflow_log_dropped_events_total \
      strmflow_log_write_errors_total \
      X-Request-Id \
      dropped_log_events \
      disk_log_write_errors
    do
      if ! grep -Fq -- "$token" "$doc"; then
        if [ -z "$missing_obs" ]; then
          missing_obs="$token"
        else
          missing_obs="$missing_obs, $token"
        fi
      fi
    done
    if [ -z "$missing_obs" ]; then
      pass "$rel_doc documents observability tokens (strmflow_log_*, X-Request-Id, /api/system/status log health)"
    else
      fail "$rel_doc is missing observability token(s): $missing_obs"
    fi
  done

  # Verify /app/logs is documented whenever docker-entrypoint.sh manages /app/logs.
  if grep -Fq -- '/app/logs' "$ENTRYPOINT_SH"; then
    for doc in "$USAGE_MD" "$README_MD" "$README_ZH_MD" "$README_JA_MD"; do
      rel_doc="${doc#"$ROOT_DIR/"}"
      if grep -Fq -- '/app/logs' "$doc"; then
        pass "$rel_doc documents /app/logs ownership and writability behavior"
      else
        fail "$rel_doc is missing /app/logs documentation (managed by docker-entrypoint.sh)"
      fi
    done
  fi

  # Verify CI jobs from .github/workflows/ci-checks.yml appear in CONTRIBUTING.md,
  # and frontend test:coverage / test:e2e scripts appear in USAGE.md and all three READMEs.
  CI_JOBS="$(
    awk '
      function flush_job() {
        if (current_key != "") {
          if (current_name != "") {
            print current_name
          } else {
            print current_key
          }
        }
        current_key = ""
        current_name = ""
      }
      {
        line = $0
        sub(/\r$/, "", line)
        if (!in_jobs) {
          if (line ~ /^jobs:[[:space:]]*$/) {
            in_jobs = 1
          }
          next
        }
        if (line ~ /^[^[:space:]#]/) {
          flush_job()
          in_jobs = 0
          next
        }
        if (line ~ /^  [A-Za-z0-9_-]+:[[:space:]]*$/) {
          flush_job()
          key = line
          sub(/^  /, "", key)
          sub(/:[[:space:]]*$/, "", key)
          current_key = key
        } else if (current_key != "" && line ~ /^    name:[[:space:]]*/) {
          name = line
          sub(/^    name:[[:space:]]*/, "", name)
          sub(/[[:space:]]+$/, "", name)
          sub(/^"/, "", name)
          sub(/"$/, "", name)
          sub(/^'\''/, "", name)
          sub(/'\''$/, "", name)
          current_name = name
        }
      }
      END {
        flush_job()
      }
    ' "$CI_CHECKS_WORKFLOW"
  )"

  if [ -z "$CI_JOBS" ]; then
    fail "Could not extract jobs from .github/workflows/ci-checks.yml"
  else
    missing_jobs=""
    old_ifs="$IFS"
    IFS='
'
    set -f
    for job in $CI_JOBS; do
      if ! grep -Fq -- "CI Checks / $job" "$CONTRIBUTING_MD"; then
        if [ -z "$missing_jobs" ]; then
          missing_jobs="CI Checks / $job"
        else
          missing_jobs="$missing_jobs, CI Checks / $job"
        fi
      fi
    done
    set +f
    IFS="$old_ifs"
    if [ -z "$missing_jobs" ]; then
      pass "CONTRIBUTING.md lists all CI Checks jobs from .github/workflows/ci-checks.yml"
    else
      fail "CONTRIBUTING.md is missing CI job(s): $missing_jobs"
    fi
  fi

  for script_name in test:coverage test:e2e; do
    if grep -Fq -- "\"$script_name\"" "$WEB_PACKAGE_JSON"; then
      for doc in "$USAGE_MD" "$README_MD" "$README_ZH_MD" "$README_JA_MD"; do
        rel_doc="${doc#"$ROOT_DIR/"}"
        if grep -Fq -- "$script_name" "$doc"; then
          pass "$rel_doc documents frontend script $script_name"
        else
          fail "$rel_doc is missing frontend script $script_name (defined in web/package.json)"
        fi
      done
    else
      fail "web/package.json is missing expected frontend script $script_name"
    fi
  done

  if [ "$FAILURES" -gt 0 ]; then
    printf '\nDocumentation drift check failed with %d error(s).\n' "$FAILURES" >&2
    return 1
  fi

  printf '\nAll documentation and deployment parity checks passed.\n'
  return 0
}

create_valid_fixture() {
  _dir="$1"
  mkdir -p "$_dir/src/metrics" "$_dir/web" "$_dir/.github/workflows"

  cat >"$_dir/Cargo.toml" <<'EOF'
[package]
name = "strmflow"
version = "0.3.3"
EOF

  cat >"$_dir/web/package.json" <<'EOF'
{
  "name": "strmflow-web",
  "version": "0.3.3",
  "scripts": {
    "test:coverage": "vitest run --coverage",
    "test:e2e": "playwright test --project=mocked"
  }
}
EOF

  cat >"$_dir/src/main.rs" <<'EOF'
fn main() {
    let _ = std::env::var("STRMFLOW_LISTEN");
}
EOF

  cat >"$_dir/src/metrics/descriptions.rs" <<'EOF'
fn register_metric_descriptions() {
    describe_counter!(
        "strmflow_http_requests_total",
        Unit::Count,
        "HTTP requests"
    );
    describe_counter!(
        "strmflow_log_dropped_events_total",
        Unit::Count,
        "Dropped log events"
    );
    describe_counter!(
        "strmflow_log_write_errors_total",
        Unit::Count,
        "Disk log write errors"
    );
}
EOF

  cat >"$_dir/docker-entrypoint.sh" <<'EOF'
#!/bin/sh
TARGET_UID="${PUID:-1000}"
TARGET_GID="${PGID:-1000}"
if [ -d /app/logs ]; then
    chown "$TARGET_UID:$TARGET_GID" /app/logs
fi
EOF

  cat >"$_dir/Dockerfile" <<'EOF'
FROM node:22-alpine
COPY web/package.json web/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
ENV STRMFLOW_LISTEN=0.0.0.0:8686
# PUID, PGID
VOLUME ["/app/data", "/Media"]
EOF

  cat >"$_dir/docker-compose.yml" <<'EOF'
services:
  strmflow:
    image: strmflow:latest
    logging:
      driver: json-file
      options:
        max-size: "10m"
        max-file: "3"
    environment:
      - STRMFLOW_LISTEN=0.0.0.0:8686
      - PUID=1000
      - PGID=1000
    volumes:
      - /Media:/Media
EOF

  cat >"$_dir/CHANGELOG.md" <<'EOF'
# Changelog

## [Unreleased]

- Keep release notes concise.
EOF

  cat >"$_dir/.github/workflows/docker.yml" <<'EOF'
jobs:
  a:
    steps:
      - name: Meta
        uses: docker/metadata-action@v6
        with:
          tags: |
            type=semver,pattern={{major}}.{{minor}},enable=${{ !contains(github.ref_name, '-') }}
          flavor: |
            latest=${{ startsWith(github.ref, 'refs/tags/v') && !contains(github.ref_name, '-') }}
      - env:
          STRMFLOW_BUILD_CHANNEL=${{ contains(github.ref_name, '-') && 'dev' || 'stable' }}
  b:
    steps:
      - name: Meta
        uses: docker/metadata-action@v6
        with:
          tags: |
            type=semver,pattern={{major}}.{{minor}},enable=${{ !contains(github.ref_name, '-') }}
          flavor: |
            latest=${{ startsWith(github.ref, 'refs/tags/v') && !contains(github.ref_name, '-') }}
      - env:
          STRMFLOW_BUILD_CHANNEL=${{ contains(github.ref_name, '-') && 'dev' || 'stable' }}
  c:
    steps:
      - name: Meta
        uses: docker/metadata-action@v6
        with:
          tags: |
            type=semver,pattern={{major}}.{{minor}},enable=${{ !contains(github.ref_name, '-') }}
          flavor: |
            latest=${{ startsWith(github.ref, 'refs/tags/v') && !contains(github.ref_name, '-') }}
      - env:
          STRMFLOW_BUILD_CHANNEL=${{ contains(github.ref_name, '-') && 'dev' || 'stable' }}
EOF

  cat >"$_dir/.github/workflows/ci-checks.yml" <<'EOF'
name: CI Checks
jobs:
  frontend:
    name: frontend
  frontend-e2e:
    name: frontend-e2e
  docs-drift:
    name: docs-drift
EOF

  cat >"$_dir/CONTRIBUTING.md" <<'EOF'
- `CI Checks / frontend`
- `CI Checks / frontend-e2e`
- `CI Checks / docs-drift`
EOF

  cat >"$_dir/USAGE.md" <<'EOF'
Version 0.3.3 (:0.3)
Platforms: linux-amd64 linux-arm64 windows-amd64 macos-arm64 macos-amd64
Env: STRMFLOW_LISTEN PUID PGID
logging:
  driver: json-file
  options:
    max-size: "10m"
    max-file: "3"
volumes:
  - /Media:/Media
Logs dir: /app/logs
Metrics: strmflow_http_* strmflow_log_* strmflow_log_dropped_events_total strmflow_log_write_errors_total
Tracing: X-Request-Id dropped_log_events disk_log_write_errors
Tests: pnpm --dir web run test:coverage && pnpm --dir web run test:e2e
EOF

  for readme_name in README.md README.zh-CN.md README.ja.md; do
    cat >"$_dir/$readme_name" <<'EOF'
Tags: :0.3.3 :0.3
Platforms: linux-amd64 linux-arm64 windows-amd64 macos-arm64 macos-amd64
logging:
  driver: json-file
  options:
    max-size: "10m"
    max-file: "3"
docker run -v /Media:/Media ghcr.io/ringopipe/strmflow:latest
Logs dir: /app/logs
Metrics: strmflow_log_dropped_events_total strmflow_log_write_errors_total
Tracing: X-Request-Id dropped_log_events disk_log_write_errors
Tests: pnpm --dir web run test:coverage && pnpm --dir web run test:e2e
EOF
  done
}

remove_line_matching() {
  _file="$1"
  _pattern="$2"
  _tmp="${_file}.tmp"
  grep -Fv -- "$_pattern" "$_file" >"$_tmp" || true
  mv "$_tmp" "$_file"
}

assert_drift_fails() {
  _label="$1"
  _base_dir="$2"
  _target_rel="$3"
  _pattern="$4"
  _expected_err="$5"
  _case_dir="$_base_dir/case"
  _err_log="$_base_dir/err.log"

  rm -rf "$_case_dir"
  cp -R "$_base_dir/valid" "$_case_dir"
  remove_line_matching "$_case_dir/$_target_rel" "$_pattern"

  if run_checks "$_case_dir" >/dev/null 2>"$_err_log"; then
    printf '[FAIL] Self-test expected drift failure for: %s\n' "$_label" >&2
    return 1
  fi
  if ! grep -Fq -- "$_expected_err" "$_err_log"; then
    printf '[FAIL] Self-test failed for unexpected reason on %s (expected %s):\n' "$_label" "$_expected_err" >&2
    cat "$_err_log" >&2
    return 1
  fi
  printf '[OK]   Self-test caught drift: %s\n' "$_label"
  return 0
}

run_self_test() {
  tmp_root="$(mktemp -d)"
  trap 'rm -rf "$tmp_root"' EXIT
  trap 'rm -rf "$tmp_root"; exit 130' HUP INT TERM
  st_failures=0

  create_valid_fixture "$tmp_root/valid"

  if run_checks "$tmp_root/valid" >/dev/null 2>"$tmp_root/baseline.err"; then
    printf '[OK]   Self-test baseline fixture passed\n'
  else
    printf '[FAIL] Self-test baseline fixture failed unexpectedly:\n' >&2
    cat "$tmp_root/baseline.err" >&2
    st_failures=$((st_failures + 1))
  fi

  assert_drift_fails "missing Compose max-size in USAGE.md" "$tmp_root" "USAGE.md" 'max-size' 'max-size' || st_failures=$((st_failures + 1))
  assert_drift_fails "missing Compose driver json-file in README.md" "$tmp_root" "README.md" 'json-file' 'driver: json-file' || st_failures=$((st_failures + 1))
  assert_drift_fails "missing X-Request-Id in USAGE.md" "$tmp_root" "USAGE.md" 'X-Request-Id' 'X-Request-Id' || st_failures=$((st_failures + 1))
  assert_drift_fails "missing dropped_log_events in README.md" "$tmp_root" "README.md" 'dropped_log_events' 'dropped_log_events' || st_failures=$((st_failures + 1))
  assert_drift_fails "missing /app/logs in USAGE.md" "$tmp_root" "USAGE.md" '/app/logs' '/app/logs' || st_failures=$((st_failures + 1))
  assert_drift_fails "missing CI Checks / frontend-e2e in CONTRIBUTING.md" "$tmp_root" "CONTRIBUTING.md" 'CI Checks / frontend-e2e' 'CI Checks / frontend-e2e' || st_failures=$((st_failures + 1))
  assert_drift_fails "missing test:coverage in README.md" "$tmp_root" "README.md" 'test:coverage' 'test:coverage' || st_failures=$((st_failures + 1))
  assert_drift_fails "missing test:e2e in USAGE.md" "$tmp_root" "USAGE.md" 'test:e2e' 'test:e2e' || st_failures=$((st_failures + 1))

  # Test adding an undocumented Prometheus metric to src/metrics/descriptions.rs
  rm -rf "$tmp_root/case"
  cp -R "$tmp_root/valid" "$tmp_root/case"
  cat >>"$tmp_root/case/src/metrics/descriptions.rs" <<'EOF'
fn extra() {
    describe_counter!(
        "strmflow_undocumented_events_total",
        Unit::Count,
        "Undocumented metric"
    );
}
EOF
  if run_checks "$tmp_root/case" >/dev/null 2>"$tmp_root/err.log"; then
    printf '[FAIL] Self-test expected drift failure for: undocumented metric in src/metrics/descriptions.rs\n' >&2
    st_failures=$((st_failures + 1))
  elif ! grep -Fq -- 'strmflow_undocumented_events_total' "$tmp_root/err.log"; then
    printf '[FAIL] Self-test failed for unexpected reason on undocumented metric:\n' >&2
    cat "$tmp_root/err.log" >&2
    st_failures=$((st_failures + 1))
  else
    printf '[OK]   Self-test caught drift: undocumented metric in src/metrics/descriptions.rs\n'
  fi

  if run_checks "$tmp_root/valid/" >/dev/null 2>"$tmp_root/trailing.err"; then
    printf '[OK]   Self-test trailing-slash root_dir passed\n'
  else
    printf '[FAIL] Self-test trailing-slash root_dir failed unexpectedly:\n' >&2
    cat "$tmp_root/trailing.err" >&2
    st_failures=$((st_failures + 1))
  fi

  if run_checks "$tmp_root/nonexistent" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected missing root_dir to fail\n' >&2
    st_failures=$((st_failures + 1))
  else
    printf '[OK]   Self-test rejected missing root_dir\n'
  fi

  rm -rf "$tmp_root"
  trap - EXIT HUP INT TERM

  if [ "$st_failures" -gt 0 ]; then
    printf '\n[FAIL] %d docs-drift self-test case(s) failed.\n' "$st_failures" >&2
    return 1
  fi

  printf '\n[OK] All docs-drift self-test cases passed.\n'
  return 0
}

if [ $# -eq 0 ]; then
  SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
  ROOT_DIR="$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)"
  run_checks "$ROOT_DIR"
  exit $?
fi

case "$1" in
  -h|--help)
    print_usage
    exit 0
    ;;
  --self-test)
    if [ $# -ne 1 ]; then
      print_usage
      exit 1
    fi
    run_self_test
    ;;
  -*)
    printf '[FAIL] Unknown option: %s\n' "$1" >&2
    print_usage
    exit 1
    ;;
  *)
    if [ $# -ne 1 ]; then
      print_usage
      exit 1
    fi
    run_checks "$1"
    ;;
esac
