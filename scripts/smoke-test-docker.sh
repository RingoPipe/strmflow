#!/bin/sh
# Zero-dependency POSIX shell smoke test for a built StrmFlow Docker image.
#
# Verifies:
#   - Default container startup, --healthcheck readiness, HTTP 200 on /healthz,
#     /readyz, /api/auth/status, /metrics (Bearer token), and / (embedded SPA HTML)
#   - Privilege drop to default non-root user (UID 1000) and clean SIGTERM exit (0)
#   - PUID/PGID behavior without CAP_CHOWN on both writable and unwritable /app/data mounts
#
# Usage:
#   scripts/smoke-test-docker.sh [--name-prefix <prefix>] [--port <port>] <image>

set -eu

NAME_PREFIX="strmflow-smoke"
PORT="8686"
IMAGE=""

print_usage() {
  cat >&2 <<'EOF'
Usage:
  smoke-test-docker.sh [--name-prefix <prefix>] [--port <port>] <image>
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    -h|--help)
      print_usage
      exit 0
      ;;
    --name-prefix)
      if [ $# -lt 2 ]; then
        print_usage
        exit 1
      fi
      NAME_PREFIX="$2"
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
      if [ -z "$IMAGE" ]; then
        IMAGE="$1"
        shift
      else
        printf '[FAIL] Unexpected positional argument: %s\n' "$1" >&2
        print_usage
        exit 1
      fi
      ;;
  esac
done

if [ -z "$IMAGE" ] && [ $# -gt 0 ]; then
  IMAGE="$1"
  shift
fi

if [ -z "$IMAGE" ] || [ $# -ne 0 ]; then
  print_usage
  exit 1
fi

DEFAULT_CONTAINER="${NAME_PREFIX}-default-$$"
WRITABLE_CONTAINER="${NAME_PREFIX}-chown-writable-$$"
METRICS_TOKEN="strmflow-docker-smoke-$$"
BODY_FILE="$(mktemp)"
WRITABLE_DATA_DIR="$(mktemp -d)"
UNWRITABLE_DATA_DIR="$(mktemp -d)"
DEFAULT_ACTIVE=0
WRITABLE_ACTIVE=0
FAILED=1

cleanup() {
  if [ "$FAILED" -ne 0 ]; then
    if [ "$DEFAULT_ACTIVE" -eq 1 ]; then
      printf '=== Container state (%s) ===\n' "$DEFAULT_CONTAINER" >&2
      docker inspect --format '{{json .State}}' "$DEFAULT_CONTAINER" 2>/dev/null || true
      printf '=== Container logs (%s) ===\n' "$DEFAULT_CONTAINER" >&2
      docker logs "$DEFAULT_CONTAINER" 2>&1 || true
    fi
    if [ "$WRITABLE_ACTIVE" -eq 1 ]; then
      printf '=== Writable container state (%s) ===\n' "$WRITABLE_CONTAINER" >&2
      docker inspect --format '{{json .State}}' "$WRITABLE_CONTAINER" 2>/dev/null || true
      printf '=== Writable container logs (%s) ===\n' "$WRITABLE_CONTAINER" >&2
      docker logs "$WRITABLE_CONTAINER" 2>&1 || true
    fi
  fi
  docker rm -f "$DEFAULT_CONTAINER" >/dev/null 2>&1 || true
  docker rm -f "$WRITABLE_CONTAINER" >/dev/null 2>&1 || true
  rm -f "$BODY_FILE"
  chmod 0755 "$UNWRITABLE_DATA_DIR" 2>/dev/null || true
  rm -rf "$WRITABLE_DATA_DIR" "$UNWRITABLE_DATA_DIR" 2>/dev/null || true
}
trap cleanup EXIT

wait_for_healthcheck() {
  container="$1"
  label="$2"
  ready=0
  attempt=1
  while [ "$attempt" -le 30 ]; do
    if [ "$(docker inspect -f '{{.State.Running}}' "$container")" != "true" ]; then
      printf '[FAIL] %s exited unexpectedly before becoming healthy.\n' "$label" >&2
      exit 1
    fi

    if docker exec "$container" /usr/local/bin/strmflow --healthcheck; then
      ready=1
      printf '[OK] %s healthcheck passed on attempt %d.\n' "$label" "$attempt"
      break
    fi

    sleep 1
    attempt=$((attempt + 1))
  done

  if [ "$ready" -ne 1 ]; then
    printf '[FAIL] Timed out waiting for %s healthcheck to succeed.\n' "$label" >&2
    exit 1
  fi
}

assert_http_200() {
  endpoint="$1"
  auth_header="${2:-}"
  if [ -n "$auth_header" ]; then
    status="$(curl -sS -o "$BODY_FILE" -w '%{http_code}' -H "$auth_header" "http://127.0.0.1:${PORT}${endpoint}")"
  else
    status="$(curl -sS -o "$BODY_FILE" -w '%{http_code}' "http://127.0.0.1:${PORT}${endpoint}")"
  fi
  if [ "$status" != "200" ]; then
    printf '[FAIL] GET %s returned HTTP %s (expected 200).\n' "$endpoint" "$status" >&2
    cat "$BODY_FILE" >&2 || true
    exit 1
  fi
  printf '[OK] GET %s => HTTP 200\n' "$endpoint"
}

# Verify default runtime container: healthcheck, HTTP endpoints, UID 1000 drop, and graceful shutdown.
DEFAULT_ACTIVE=1
docker run -d \
  --name "$DEFAULT_CONTAINER" \
  -p "127.0.0.1:${PORT}:8686" \
  -e TZ=UTC \
  -e STRMFLOW_METRICS_TOKEN="$METRICS_TOKEN" \
  -e STRMFLOW_METRICS_LOOPBACK_ONLY=false \
  "$IMAGE"

wait_for_healthcheck "$DEFAULT_CONTAINER" "Default container"

assert_http_200 "/healthz"
assert_http_200 "/readyz"
assert_http_200 "/api/auth/status"
printf '[OK] GET /api/auth/status body => %s\n' "$(cat "$BODY_FILE")"
assert_http_200 "/metrics" "Authorization: Bearer ${METRICS_TOKEN}"
assert_http_200 "/"
if ! grep -Eiq '<!doctype html|<html' "$BODY_FILE"; then
  printf '[FAIL] GET / did not return embedded SPA HTML.\n' >&2
  head -c 512 "$BODY_FILE" >&2 || true
  exit 1
fi
printf '[OK] GET / returned embedded SPA HTML.\n'

PROC_UID="$(docker exec "$DEFAULT_CONTAINER" awk '/^Uid:/ { print $2 }' /proc/1/status)"
printf '[OK] Container PID 1 UID => %s\n' "$PROC_UID"
if [ "$PROC_UID" != "1000" ]; then
  printf '[FAIL] Expected docker-entrypoint.sh to run strmflow as UID 1000, got UID %s.\n' "$PROC_UID" >&2
  exit 1
fi

docker stop --time 15 "$DEFAULT_CONTAINER" >/dev/null
EXIT_CODE="$(docker inspect -f '{{.State.ExitCode}}' "$DEFAULT_CONTAINER")"
printf '[OK] Container exit code => %s\n' "$EXIT_CODE"
if [ "$EXIT_CODE" != "0" ]; then
  printf '[FAIL] Expected graceful shutdown exit code 0, got %s.\n' "$EXIT_CODE" >&2
  exit 1
fi
docker rm -f "$DEFAULT_CONTAINER" >/dev/null 2>&1 || true
DEFAULT_ACTIVE=0

# Verify PUID/PGID behavior without CAP_CHOWN on a writable /app/data mount.
TARGET_UID="2000"
TARGET_GID="2000"
chmod 0777 "$WRITABLE_DATA_DIR"

WRITABLE_ACTIVE=1
docker run -d \
  --name "$WRITABLE_CONTAINER" \
  --cap-drop=CHOWN \
  -e TZ=UTC \
  -e PUID="$TARGET_UID" \
  -e PGID="$TARGET_GID" \
  -v "${WRITABLE_DATA_DIR}:/app/data" \
  "$IMAGE"

wait_for_healthcheck "$WRITABLE_CONTAINER" "Writable --cap-drop=CHOWN container"

PROC_UID="$(docker exec "$WRITABLE_CONTAINER" awk '/^Uid:/ { print $2 }' /proc/1/status)"
PROC_GID="$(docker exec "$WRITABLE_CONTAINER" awk '/^Gid:/ { print $2 }' /proc/1/status)"
printf '[OK] Writable --cap-drop=CHOWN PID 1 UID:GID => %s:%s\n' "$PROC_UID" "$PROC_GID"
if [ "$PROC_UID" != "$TARGET_UID" ] || [ "$PROC_GID" != "$TARGET_GID" ]; then
  printf '[FAIL] Expected strmflow to run as %s:%s, got %s:%s.\n' "$TARGET_UID" "$TARGET_GID" "$PROC_UID" "$PROC_GID" >&2
  exit 1
fi

WRITABLE_LOGS="$(docker logs "$WRITABLE_CONTAINER" 2>&1)"
if ! printf '%s\n' "$WRITABLE_LOGS" | grep -Fq "failed to chown /app/data to ${TARGET_UID}:${TARGET_GID}"; then
  printf '[FAIL] Expected chown failure warning in container logs, got:\n%s\n' "$WRITABLE_LOGS" >&2
  exit 1
fi

docker stop --time 15 "$WRITABLE_CONTAINER" >/dev/null
EXIT_CODE="$(docker inspect -f '{{.State.ExitCode}}' "$WRITABLE_CONTAINER")"
if [ "$EXIT_CODE" != "0" ]; then
  printf '[FAIL] Expected graceful shutdown exit code 0, got %s.\n' "$EXIT_CODE" >&2
  exit 1
fi
docker rm -f "$WRITABLE_CONTAINER" >/dev/null 2>&1 || true
WRITABLE_ACTIVE=0

# Verify unwritable /app/data mount without CAP_CHOWN fails fast with an actionable permission error.
chmod 0555 "$UNWRITABLE_DATA_DIR"

set +e
UNWRITABLE_OUTPUT="$(
  docker run --rm \
    --cap-drop=CHOWN \
    -e TZ=UTC \
    -e PUID="$TARGET_UID" \
    -e PGID="$TARGET_GID" \
    -v "${UNWRITABLE_DATA_DIR}:/app/data" \
    "$IMAGE" 2>&1
)"
UNWRITABLE_EXIT=$?
set -e

printf '[OK] Unwritable --cap-drop=CHOWN exit code => %s\n' "$UNWRITABLE_EXIT"
printf '%s\n' "$UNWRITABLE_OUTPUT"

if [ "$UNWRITABLE_EXIT" -eq 0 ]; then
  printf '[FAIL] Expected unwritable --cap-drop=CHOWN container to exit non-zero.\n' >&2
  exit 1
fi

if ! printf '%s\n' "$UNWRITABLE_OUTPUT" | grep -Fq "/app/data is not writable by ${TARGET_UID}:${TARGET_GID}"; then
  printf '[FAIL] Expected actionable permission error naming /app/data and %s:%s.\n' "$TARGET_UID" "$TARGET_GID" >&2
  exit 1
fi

FAILED=0
exit 0
