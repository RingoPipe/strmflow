#!/bin/sh
# Zero-dependency POSIX shell validator for Conventional Commits 1.0.0 headers.
#
# Usage:
#   scripts/check-conventional-commit.sh [--strict] --file <commit-msg-file>
#   scripts/check-conventional-commit.sh [--strict] --message <header-string>
#   scripts/check-conventional-commit.sh [--strict] --range <base..head>
#   scripts/check-conventional-commit.sh --self-test
#   scripts/check-conventional-commit.sh [--strict] <file-or-header-string>
#   printf '%s\n' "feat(sync): example" | scripts/check-conventional-commit.sh [--strict]

set -eu

ALLOWED_TYPES='feat|fix|docs|style|refactor|perf|test|build|ci|chore|revert'
SCOPE_SEGMENT='[A-Za-z0-9][A-Za-z0-9._/-]*'
HEADER_REGEX="^(${ALLOWED_TYPES})(\(${SCOPE_SEGMENT}(,${SCOPE_SEGMENT})*\))?!?: [^[:space:]].*$"
EXEMPT_REGEX="^(Merge branch '[^']+'( .+)?|Merge remote-tracking branch '[^']+'( .+)?|Merge pull request #[0-9]+( .+)?|Revert \".+\")$"
STRICT_MODE=0

print_usage() {
  cat >&2 <<'EOF'
Usage:
  check-conventional-commit.sh [--strict] --file <path>
  check-conventional-commit.sh [--strict] --message <header>
  check-conventional-commit.sh [--strict] --range <base..head>
  check-conventional-commit.sh --self-test
  check-conventional-commit.sh [--strict] <file-or-header>
EOF
}

print_guidance() {
  cat >&2 <<'EOF'
Expected Conventional Commits 1.0.0 header format:
  <type>(<scope>)<!>: <description>

Allowed types:
  feat, fix, docs, style, refactor, perf, test, build, ci, chore, revert

Examples:
  feat(sync): handle incremental overflow
  fix(db,engine): coordinate transactional updates
  fix!: drop legacy config
  ci: add conventional commits workflow
EOF
}

validate_header() {
  raw_header="$1"
  context_label="${2:-Commit header}"

  # Extract first line and strip CR for Windows Git Bash compatibility.
  header="$(printf '%s\n' "$raw_header" | sed -n '1p' | tr -d '\r')"

  if [ -z "$header" ]; then
    printf '[FAIL] %s is empty.\n\n' "$context_label" >&2
    print_guidance
    return 1
  fi

  # Exempt standard automatic Git merge and revert headers unless --strict is enabled.
  if [ "$STRICT_MODE" -eq 0 ]; then
    if printf '%s\n' "$header" | grep -Eq -- "$EXEMPT_REGEX"; then
      return 0
    fi
  fi

  if printf '%s\n' "$header" | grep -Eq -- "$HEADER_REGEX"; then
    return 0
  fi

  printf '[FAIL] %s violates Conventional Commits 1.0.0:\n  %s\n\n' "$context_label" "$header" >&2
  print_guidance
  return 1
}

validate_file() {
  file_path="$1"

  if [ ! -f "$file_path" ] || [ ! -r "$file_path" ]; then
    printf '[FAIL] Commit message file not found or not readable: %s\n' "$file_path" >&2
    return 1
  fi

  first_line="$(sed -n '1p' "$file_path" | tr -d '\r')"
  validate_header "$first_line" "Commit message ($file_path)"
}

validate_range() {
  rev_range="$1"

  if ! commits="$(git rev-list --no-merges "$rev_range")"; then
    printf '[FAIL] Failed to list commits for range: %s\n' "$rev_range" >&2
    return 1
  fi

  if [ -z "$commits" ]; then
    printf '[OK] No non-merge commits found in range %s.\n' "$rev_range"
    return 0
  fi

  failures=0
  checked=0

  for sha in $commits; do
    checked=$((checked + 1))
    short_sha="$(git rev-parse --short "$sha")"
    subject="$(git show -s --format=%s "$sha")"
    if ! validate_header "$subject" "Commit $short_sha"; then
      failures=$((failures + 1))
      printf '\n' >&2
    fi
  done

  if [ "$failures" -gt 0 ]; then
    printf '[FAIL] %d of %d non-merge commit(s) in %s failed Conventional Commits validation.\n' \
      "$failures" "$checked" "$rev_range" >&2
    return 1
  fi

  printf '[OK] All %d non-merge commit(s) in %s follow Conventional Commits 1.0.0.\n' \
    "$checked" "$rev_range"
  return 0
}

assert_valid() {
  header="$1"
  if ! validate_header "$header" "Self-test" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected valid header to pass (strict=%d): %s\n' "$STRICT_MODE" "$header" >&2
    return 1
  fi
}

assert_invalid() {
  header="$1"
  if validate_header "$header" "Self-test" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected invalid header to fail (strict=%d): %s\n' "$STRICT_MODE" "$header" >&2
    return 1
  fi
}

run_self_test() {
  saved_strict="$STRICT_MODE"
  failures=0

  # Default mode: standard Conventional Commits and narrow automatic Git headers pass.
  STRICT_MODE=0
  for header in \
    'feat(sync): handle incremental overflow' \
    'fix(db,engine): coordinate transactional updates' \
    'feat(api,db,web): add multi-scope support' \
    'fix(db,engine)!: breaking multi-scope change' \
    'fix!: drop legacy config' \
    'ci: add conventional commits workflow' \
    'revert: undo previous change' \
    "Merge branch 'main'" \
    "Merge branch 'feat/ci' into main" \
    "Merge remote-tracking branch 'origin/main'" \
    'Merge pull request #42 from RingoPipe/ci-hardening' \
    'Revert "feat: old behavior"'
  do
    assert_valid "$header" || failures=$((failures + 1))
  done

  for header in \
    'Fix task sync progress visibility' \
    'Feat(sync): uppercase type' \
    'feat:missing space after colon' \
    'feat(): empty scope' \
    'fix(,db): leading comma in scope' \
    'fix(db,): trailing comma in scope' \
    'fix(db,,engine): empty scope segment' \
    'fix(db, engine): space after comma in scope' \
    'fix(,): only comma in scope' \
    'update readme' \
    'feat:   ' \
    'Merge anything' \
    'Revert anything' \
    'Merge pull request #abc' \
    'Revert ""' \
    ''
  do
    assert_invalid "$header" || failures=$((failures + 1))
  done

  # Strict mode: Conventional Commits pass, all Merge/Revert exemptions are rejected.
  STRICT_MODE=1
  for header in \
    'feat(sync): handle incremental overflow' \
    'fix(db,engine): coordinate transactional updates' \
    'revert: undo previous change'
  do
    assert_valid "$header" || failures=$((failures + 1))
  done

  for header in \
    "Merge branch 'main'" \
    "Merge branch 'feat/ci' into main" \
    "Merge remote-tracking branch 'origin/main'" \
    'Merge pull request #42 from RingoPipe/ci-hardening' \
    'Revert "feat: old behavior"' \
    'Merge anything' \
    'Revert anything'
  do
    assert_invalid "$header" || failures=$((failures + 1))
  done

  STRICT_MODE="$saved_strict"

  if [ "$failures" -gt 0 ]; then
    printf '[FAIL] %d self-test case(s) failed.\n' "$failures" >&2
    return 1
  fi

  printf '[OK] All Conventional Commits self-test cases passed.\n'
  return 0
}

while [ $# -gt 0 ]; do
  case "$1" in
    --strict)
      STRICT_MODE=1
      shift
      ;;
    *)
      break
      ;;
  esac
done

if [ $# -eq 0 ]; then
  if [ -t 0 ]; then
    print_usage
    exit 1
  fi
  IFS= read -r stdin_line || [ -n "$stdin_line" ]
  validate_header "$stdin_line" "Commit header"
  exit $?
fi

case "$1" in
  -h|--help)
    print_usage
    exit 0
    ;;
  --file)
    if [ $# -ne 2 ]; then
      print_usage
      exit 1
    fi
    validate_file "$2"
    ;;
  --message)
    if [ $# -ne 2 ]; then
      print_usage
      exit 1
    fi
    validate_header "$2" "Message"
    ;;
  --range)
    if [ $# -ne 2 ]; then
      print_usage
      exit 1
    fi
    validate_range "$2"
    ;;
  --self-test)
    if [ $# -ne 1 ]; then
      print_usage
      exit 1
    fi
    run_self_test
    ;;
  *)
    if [ $# -ne 1 ]; then
      print_usage
      exit 1
    fi
    if [ -f "$1" ]; then
      validate_file "$1"
    else
      validate_header "$1" "Message"
    fi
    ;;
esac
