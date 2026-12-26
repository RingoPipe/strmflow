#!/bin/sh
# Zero-dependency POSIX shell smoke test for a built StrmFlow binary.
#
# Verifies:
#   1. --version output (and optional expected version match)
#   2. Launching with an isolated temporary --data-dir on a loopback port
#   3. --healthcheck readiness probe
#   4. HTTP 200 responses on /healthz, /readyz, /api/auth/status, /metrics, and GET / (embedded SPA HTML)
#   5. Graceful shutdown on SIGTERM with exit code 0
#
# Usage:
#   scripts/smoke-test-binary.sh [--expected-version <semver>] [--port <port>] <binary-path>

set -eu

PORT="18686"
EXPECTED_VERSION=""
BINARY=""

print_usage() {
  cat >&2 <<'EOF'
Usage:
  smoke-test-binary.sh [--expected-version <semver>] [--port <port>] <binary-path>
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    -h|--help)
      print_usage
      exit 0
      ;;
    --expected-version)
      if [ $# -lt 2 ]; then
        print_usage
        exit 1
      fi
      EXPECTED_VERSION="$2"
      shift 2
      ;;
    --port)
      if [ $# -lt 2 ]; then
        print_usage
        exit 1
      fi
      PORT="$2"
      shift 2
      ;;
    --)
      shift
      break
      ;;
    -*)
      printf '[FAIL] Unknown option: %s\n' "$1" >&2
      print_usage
      exit 1
      ;;
    *)
      if [ -z "$BINARY" ]; then
        BINARY="$1"
        shift
      else
        printf '[FAIL] Unexpected positional argument: %s\n' "$1" >&2
        print_usage
        exit 1
      fi
      ;;
  esac
done

if [ -z "$BINARY" ] && [ $# -gt 0 ]; then
  BINARY="$1"
  shift
fi

if [ -z "$BINARY" ] || [ $# -ne 0 ]; then
  print_usage
  exit 1
fi

case "$PORT" in
  ''|*[!0-9]*)
    printf '[FAIL] --port must be a valid TCP port number (1-65535), got: %s\n' "$PORT" >&2
    exit 1
    ;;
esac
if [ "$PORT" -lt 1 ] || [ "$PORT" -gt 65535 ]; then
  printf '[FAIL] --port must be between 1 and 65535, got: %s\n' "$PORT" >&2
  exit 1
fi

if ! command -v curl >/dev/null 2>&1; then
  printf '[FAIL] Required tool not found on PATH: curl\n' >&2
  exit 1
fi

if [ ! -f "$BINARY" ] || [ ! -x "$BINARY" ]; then
  printf '[FAIL] Binary not found or not executable: %s\n' "$BINARY" >&2
  exit 1
fi

if ! VERSION_OUT="$("$BINARY" --version 2>&1)"; then
  printf '[FAIL] %s --version failed:\n%s\n' "$BINARY" "$VERSION_OUT" >&2
  exit 1
fi
printf '[OK] --version => %s\n' "$VERSION_OUT"
case "$VERSION_OUT" in
  strmflow\ *)
    ;;
  *)
    printf '[FAIL] Unexpected --version output: %s\n' "$VERSION_OUT" >&2
    exit 1
    ;;
esac

if [ -n "$EXPECTED_VERSION" ]; then
  EXPECTED_TRIMMED="${EXPECTED_VERSION#v}"
  case "$VERSION_OUT" in
    *"$EXPECTED_TRIMMED"*)
      printf '[OK] --version matches expected version %s\n' "$EXPECTED_TRIMMED"
      ;;
    *)
      printf '[FAIL] Expected --version to contain %s, got: %s\n' "$EXPECTED_TRIMMED" "$VERSION_OUT" >&2
      exit 1
      ;;
  esac
fi

SERVER_PID=""
FAILED=1
CLEANED_UP=0
TMP_DIR="$(mktemp -d)"
DATA_DIR="${TMP_DIR}/data"
LOG_FILE="${TMP_DIR}/strmflow.log"
BODY_FILE="${TMP_DIR}/response.body"

cleanup() {
  if [ "$CLEANED_UP" -ne 0 ]; then
    return 0
  fi
  CLEANED_UP=1
  if [ "$FAILED" -ne 0 ] && [ -f "$LOG_FILE" ]; then
    printf '=== StrmFlow server logs ===\n' >&2
    cat "$LOG_FILE" >&2 || true
  fi
  if [ -n "$SERVER_PID" ] && kill -0 "$SERVER_PID" 2>/dev/null; then
    kill -TERM "$SERVER_PID" 2>/dev/null || true
    sleep 1
    kill -KILL "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT
trap 'cleanup; exit 130' HUP INT TERM

mkdir -p "$DATA_DIR"

LISTEN_ADDR="127.0.0.1:${PORT}"
BASE_URL="http://${LISTEN_ADDR}"
METRICS_TOKEN="strmflow-smoke-metrics-$$"

"$BINARY" \
  --listen "$LISTEN_ADDR" \
  --data-dir "$DATA_DIR" \
  --metrics-token "$METRICS_TOKEN" \
  >"$LOG_FILE" 2>&1 &
SERVER_PID=$!

READY=0
attempt=1
while [ "$attempt" -le 30 ]; do
  if ! kill -0 "$SERVER_PID" 2>/dev/null; then
    printf '[FAIL] StrmFlow exited unexpectedly before becoming healthy.\n' >&2
    exit 1
  fi

  if "$BINARY" --healthcheck --listen "$LISTEN_ADDR" >/dev/null 2>&1; then
    READY=1
    printf '[OK] --healthcheck passed on attempt %d.\n' "$attempt"
    break
  fi

  sleep 1
  attempt=$((attempt + 1))
done

if [ "$READY" -ne 1 ]; then
  printf '[FAIL] Timed out waiting for %s --healthcheck to succeed.\n' "$BINARY" >&2
  exit 1
fi

assert_http_200() {
  endpoint="$1"
  auth_header="${2:-}"
  if [ -n "$auth_header" ]; then
    status="$(curl -sS --connect-timeout 5 --max-time 15 -o "$BODY_FILE" -w '%{http_code}' -H "$auth_header" "${BASE_URL}${endpoint}")"
  else
    status="$(curl -sS --connect-timeout 5 --max-time 15 -o "$BODY_FILE" -w '%{http_code}' "${BASE_URL}${endpoint}")"
  fi

  if [ "$status" != "200" ]; then
    printf '[FAIL] GET %s returned HTTP %s (expected 200).\n' "$endpoint" "$status" >&2
    printf 'Response body:\n' >&2
    cat "$BODY_FILE" >&2 || true
    printf '\n' >&2
    exit 1
  fi
  printf '[OK] GET %s => HTTP 200\n' "$endpoint"
}

assert_http_200 "/healthz"
assert_http_200 "/readyz"
assert_http_200 "/api/auth/status"
assert_http_200 "/metrics" "Authorization: Bearer ${METRICS_TOKEN}"
assert_http_200 "/"

if ! grep -Eiq '<!doctype html|<html' "$BODY_FILE"; then
  printf '[FAIL] GET / did not return embedded SPA HTML.\n' >&2
  head -c 512 "$BODY_FILE" >&2 || true
  printf '\n' >&2
  exit 1
fi
printf '[OK] GET / returned embedded SPA HTML.\n'

kill -TERM "$SERVER_PID"

STOPPED=0
wait_attempt=1
while [ "$wait_attempt" -le 15 ]; do
  if ! kill -0 "$SERVER_PID" 2>/dev/null; then
    STOPPED=1
    break
  fi
  sleep 1
  wait_attempt=$((wait_attempt + 1))
done

if [ "$STOPPED" -ne 1 ]; then
  printf '[FAIL] Timed out waiting for StrmFlow (PID %s) to shut down gracefully.\n' "$SERVER_PID" >&2
  exit 1
fi

set +e
wait "$SERVER_PID"
EXIT_CODE=$?
set -e
SERVER_PID=""

if [ "$EXIT_CODE" -ne 0 ]; then
  printf '[FAIL] Expected graceful shutdown exit code 0, got %d.\n' "$EXIT_CODE" >&2
  exit 1
fi

printf '[OK] Graceful shutdown exited with code 0.\n'
FAILED=0
exit 0
