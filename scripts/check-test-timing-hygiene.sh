#!/bin/sh
# Zero-dependency POSIX shell static guard for Rust async test timing hygiene.
#
# Scans Rust source and test files under src/ and tests/ and rejects:
#   - Tight wall-clock elapsed ceilings (< 2000ms via Duration::from_millis)
#   - Sub-200ms loopback HTTP client timeouts (.timeout / .read_timeout / .connect_timeout)
#
# Usage:
#   scripts/check-test-timing-hygiene.sh [root_dir]
#   scripts/check-test-timing-hygiene.sh --self-test

set -eu

print_usage() {
  cat >&2 <<'EOF'
Usage:
  check-test-timing-hygiene.sh [root_dir]
  check-test-timing-hygiene.sh --self-test
EOF
}

scan_file() {
  file_path="$1"
  awk -v file="$file_path" '
    BEGIN {
      failures = 0
    }
    {
      line = $0
      sub(/\r$/, "", line)
      trimmed = line
      sub(/^[[:space:]]+/, "", trimmed)

      # Skip empty lines and pure line comments.
      if (trimmed == "" || substr(trimmed, 1, 2) == "//") {
        next
      }

      # Strip trailing inline line comment to avoid matching commented-out examples.
      code = trimmed
      idx = index(code, "//")
      if (idx > 0) {
        code = substr(code, 1, idx - 1)
      }

      # Rule 1: elapsed ceiling using Duration::from_millis(N) where N < 2000.
      if (match(code, /elapsed[^;]*<=?[[:space:]]*(std::time::|tokio::time::)?Duration::from_millis\([0-9_]+\)/)) {
        seg = substr(code, RSTART, RLENGTH)
        if (match(seg, /from_millis\([0-9_]+\)/)) {
          num = substr(seg, RSTART + 12, RLENGTH - 13)
          gsub(/_/, "", num)
          val = num + 0
          if (val < 2000) {
            printf "[FAIL] %s:%d: tight wall-clock elapsed ceiling (%dms < 2000ms): %s\n", file, NR, val, trimmed > "/dev/stderr"
            failures++
          }
        }
      }

      # Rule 2: sub-200ms HTTP client timeout (.timeout / .read_timeout / .connect_timeout).
      if (match(code, /\.(timeout|read_timeout|connect_timeout)\([[:space:]]*(std::time::)?Duration::from_millis\([0-9_]+\)[[:space:]]*\)/)) {
        seg = substr(code, RSTART, RLENGTH)
        if (match(seg, /from_millis\([0-9_]+\)/)) {
          num = substr(seg, RSTART + 12, RLENGTH - 13)
          gsub(/_/, "", num)
          val = num + 0
          if (val < 200) {
            printf "[FAIL] %s:%d: sub-200ms HTTP client timeout (%dms < 200ms): %s\n", file, NR, val, trimmed > "/dev/stderr"
            failures++
          }
        }
      }
    }
    END {
      if (failures > 0) {
        exit 1
      }
      exit 0
    }
  ' "$file_path"
}

scan_root() {
  root_dir="$1"
  if [ ! -d "$root_dir" ]; then
    printf '[FAIL] Target root directory not found: %s\n' "$root_dir" >&2
    return 1
  fi

  file_list="$(mktemp)"
  trap 'rm -f "$file_list"' EXIT
  trap 'rm -f "$file_list"; exit 130' HUP INT TERM

  : >"$file_list"
  for sub in src tests; do
    if [ -d "$root_dir/$sub" ]; then
      find "$root_dir/$sub" -type f -name '*.rs' | sort >>"$file_list"
    fi
  done

  checked=0
  failures=0
  while IFS= read -r rs_file; do
    if [ -z "$rs_file" ]; then
      continue
    fi
    checked=$((checked + 1))
    if ! scan_file "$rs_file"; then
      failures=$((failures + 1))
    fi
  done <"$file_list"

  rm -f "$file_list"
  trap - EXIT HUP INT TERM

  if [ "$checked" -eq 0 ]; then
    printf '[FAIL] No Rust files found under %s/src or %s/tests.\n' "$root_dir" "$root_dir" >&2
    return 1
  fi

  if [ "$failures" -gt 0 ]; then
    printf '\n[FAIL] Test timing hygiene check found violations in %d file(s) across %d Rust file(s).\n' \
      "$failures" "$checked" >&2
    cat >&2 <<'EOF'
Guidance:
  - Prove concurrency with tokio::sync::Barrier or AtomicUsize peak counters + bounded deadlock guards.
  - Use deterministic state checks or Windows-safe ceilings (>= 2s) instead of tight elapsed() bounds.
  - Use >= 200ms loopback HTTP client timeouts (e.g. 250ms-300ms) with Notify-blocked slow handlers.
EOF
    return 1
  fi

  printf '[OK] Test timing hygiene check passed (%d Rust file(s) inspected).\n' "$checked"
  return 0
}

assert_snippet_passes() {
  tmp_file="$1"
  snippet="$2"
  printf '%s\n' "$snippet" >"$tmp_file"
  if ! scan_file "$tmp_file" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected snippet to pass: %s\n' "$snippet" >&2
    return 1
  fi
}

assert_snippet_fails() {
  tmp_file="$1"
  snippet="$2"
  printf '%s\n' "$snippet" >"$tmp_file"
  if scan_file "$tmp_file" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected snippet to fail: %s\n' "$snippet" >&2
    return 1
  fi
}

run_self_test() {
  tmp_file="$(mktemp)"
  trap 'rm -f "$tmp_file"' EXIT
  trap 'rm -f "$tmp_file"; exit 130' HUP INT TERM
  failures=0

  # Valid snippets that MUST pass:
  assert_snippet_passes "$tmp_file" 'assert!(started.elapsed() < Duration::from_secs(2));' || failures=$((failures + 1))
  assert_snippet_passes "$tmp_file" 'assert!(elapsed < Duration::from_millis(2400));' || failures=$((failures + 1))
  assert_snippet_passes "$tmp_file" 'let req = client.get(url).timeout(Duration::from_millis(250));' || failures=$((failures + 1))
  assert_snippet_passes "$tmp_file" 'let cli = Client::builder().read_timeout(Duration::from_millis(300)).build();' || failures=$((failures + 1))
  assert_snippet_passes "$tmp_file" '// assert!(started.elapsed() < Duration::from_millis(300));' || failures=$((failures + 1))

  # Invalid snippets that MUST fail:
  assert_snippet_fails "$tmp_file" 'assert!(started.elapsed() < Duration::from_millis(300));' || failures=$((failures + 1))
  assert_snippet_fails "$tmp_file" 'assert!(elapsed <= Duration::from_millis(550));' || failures=$((failures + 1))
  assert_snippet_fails "$tmp_file" 'assert!(elapsed < std::time::Duration::from_millis(1500));' || failures=$((failures + 1))
  assert_snippet_fails "$tmp_file" 'assert!(elapsed < tokio::time::Duration::from_millis(1_500));' || failures=$((failures + 1))
  assert_snippet_fails "$tmp_file" 'let req = client.get(url).timeout(Duration::from_millis(50));' || failures=$((failures + 1))
  assert_snippet_fails "$tmp_file" 'let cli = Client::builder().read_timeout(Duration::from_millis(120)).build();' || failures=$((failures + 1))
  assert_snippet_fails "$tmp_file" 'let cli = Client::builder().connect_timeout(Duration::from_millis(100)).build();' || failures=$((failures + 1))

  rm -f "$tmp_file"
  trap - EXIT HUP INT TERM

  if scan_root "/nonexistent-strmflow-timing-dir-$$" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected scan_root to reject nonexistent directory\n' >&2
    failures=$((failures + 1))
  fi

  if [ "$failures" -gt 0 ]; then
    printf '[FAIL] %d timing-hygiene self-test case(s) failed.\n' "$failures" >&2
    return 1
  fi

  printf '[OK] All timing-hygiene self-test cases passed.\n'
  return 0
}

if [ $# -eq 0 ]; then
  SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
  ROOT_DIR="$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)"
  scan_root "$ROOT_DIR"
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
    scan_root "$1"
    ;;
esac
