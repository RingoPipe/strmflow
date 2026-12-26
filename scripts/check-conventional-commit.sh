#!/bin/sh
# Zero-dependency POSIX shell validator for Conventional Commits 1.0.0.
#
# Usage:
#   scripts/check-conventional-commit.sh [--strict] [--allow-merge-commits] [--allow-revert-commits] --file <commit-msg-file>
#   scripts/check-conventional-commit.sh [--strict] [--allow-revert-commits] --message <commit-message>
#   scripts/check-conventional-commit.sh [--strict] [--allow-merge-commits] [--allow-revert-commits] --range <rev-range>
#   scripts/check-conventional-commit.sh --self-test
#   scripts/check-conventional-commit.sh [--strict] [--allow-revert-commits] <file-or-message>
#   printf '%s\n' "feat(sync): example" | scripts/check-conventional-commit.sh [--strict] [--allow-revert-commits]

set -eu

ALLOWED_TYPES='feat|fix|docs|style|refactor|perf|test|build|ci|chore|revert'
SCOPE_SEGMENT='[A-Za-z0-9][A-Za-z0-9._/-]*'
HEADER_REGEX="^(${ALLOWED_TYPES})(\(${SCOPE_SEGMENT}(,${SCOPE_SEGMENT})*\))?!?: [^[:space:]].*$"
MERGE_HEADER_REGEX="^(Merge branch '[^']+'( .+)?|Merge remote-tracking branch '[^']+'( .+)?|Merge pull request #[0-9]+( .+)?|Merge tag '[^']+'( .+)?)$"
REVERT_HEADER_REGEX='^Revert ".+"$'
EXEMPT_REGEX="^(Merge branch '[^']+'( .+)?|Merge remote-tracking branch '[^']+'( .+)?|Merge pull request #[0-9]+( .+)?|Merge tag '[^']+'( .+)?|Revert \".+\")$"
STRICT_MODE=0
ALLOW_MERGE_COMMITS=0
ALLOW_REVERT_COMMITS=0

print_usage() {
  cat >&2 <<'EOF'
Usage:
  check-conventional-commit.sh [--strict] [--allow-merge-commits] [--allow-revert-commits] --file <path>
  check-conventional-commit.sh [--strict] [--allow-revert-commits] --message <message>
  check-conventional-commit.sh [--strict] [--allow-merge-commits] [--allow-revert-commits] --range <rev-range>
  check-conventional-commit.sh --self-test
  check-conventional-commit.sh [--strict] [--allow-revert-commits] <file-or-message>
EOF
}

print_guidance() {
  cat >&2 <<'EOF'
Expected Conventional Commits 1.0.0 format:
  <type>(<scope>)<!>: <description>

  [optional body separated by a blank line]

  [optional footer(s), e.g. BREAKING CHANGE: <description> or BREAKING-CHANGE: <description>]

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
  elif [ "$ALLOW_REVERT_COMMITS" -eq 1 ]; then
    if printf '%s\n' "$header" | grep -Eq -- "$REVERT_HEADER_REGEX"; then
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

validate_body_and_footers() {
  raw_message="$1"
  context_label="${2:-Commit message}"

  err_msg="$(
    printf '%s\n' "$raw_message" | tr -d '\r' | awk '
      BEGIN {
        has_non_blank_after_1 = 0
        line2_non_blank = 0
        prev_line = ""
        prev_is_footer = 0
        err = ""
      }
      NR == 1 {
        prev_line = $0
        next
      }
      {
        if (NR == 2 && $0 != "") {
          line2_non_blank = 1
        }
        if ($0 != "") {
          has_non_blank_after_1 = 1
        }

        lower = tolower($0)
        if (lower ~ /^breaking([[:space:]_-]+)change([[:space:]]*[:#]|$)/) {
          if ($0 !~ /^(BREAKING CHANGE|BREAKING-CHANGE): [^[:space:]].*$/) {
            err = "Invalid breaking-change footer syntax on line " NR ": \"" $0 "\" (expected \"BREAKING CHANGE: <description>\" or \"BREAKING-CHANGE: <description>\")"
            exit 1
          }
          if (NR < 3 || (prev_line != "" && !prev_is_footer)) {
            err = "Breaking-change footer on line " NR " must be separated from the header/body by a blank line"
            exit 1
          }
        }

        if ($0 ~ /^(BREAKING CHANGE|BREAKING-CHANGE|[A-Za-z0-9-]+): / || $0 ~ /^[A-Za-z0-9-]+ #/) {
          prev_is_footer = 1
        } else {
          prev_is_footer = 0
        }
        prev_line = $0
      }
      END {
        if (err != "") {
          print err
          exit 1
        }
        if (has_non_blank_after_1 && line2_non_blank) {
          print "Commit body or footer must be separated from the header by a blank line"
          exit 1
        }
      }
    '
  )" || {
    printf '[FAIL] %s violates Conventional Commits 1.0.0:\n  %s\n\n' "$context_label" "$err_msg" >&2
    print_guidance
    return 1
  }

  return 0
}

validate_message() {
  raw_message="$1"
  context_label="${2:-Commit message}"

  if ! validate_header "$raw_message" "$context_label"; then
    return 1
  fi

  header="$(printf '%s\n' "$raw_message" | sed -n '1p' | tr -d '\r')"
  if [ "$STRICT_MODE" -eq 0 ]; then
    if printf '%s\n' "$header" | grep -Eq -- "$EXEMPT_REGEX"; then
      return 0
    fi
  elif [ "$ALLOW_REVERT_COMMITS" -eq 1 ]; then
    if printf '%s\n' "$header" | grep -Eq -- "$REVERT_HEADER_REGEX"; then
      return 0
    fi
  fi

  validate_body_and_footers "$raw_message" "$context_label"
}

validate_file() {
  file_path="$1"

  if [ ! -f "$file_path" ] || [ ! -r "$file_path" ]; then
    printf '[FAIL] Commit message file not found or not readable: %s\n' "$file_path" >&2
    return 1
  fi

  cleaned_message="$(
    tr -d '\r' <"$file_path" | awk '
      /^# ------------------------ >8 ------------------------$/ { exit }
      /^#/ { next }
      { print }
    '
  )"
  validate_message "$cleaned_message" "Commit message ($file_path)"
}

validate_commit_sha() {
  sha="$1"
  short_sha="$(git rev-parse --short "$sha")"
  parents="$(git show -s --format=%P "$sha")"
  parent_count=0
  for _p in $parents; do
    parent_count=$((parent_count + 1))
  done

  full_message="$(git show -s --format=%B "$sha")"
  header="$(printf '%s\n' "$full_message" | sed -n '1p' | tr -d '\r')"

  if [ "$parent_count" -ge 2 ]; then
    if [ "$ALLOW_MERGE_COMMITS" -eq 1 ]; then
      if printf '%s\n' "$header" | grep -Eq -- "$MERGE_HEADER_REGEX"; then
        return 0
      fi
      if validate_message "$full_message" "Merge commit $short_sha"; then
        return 0
      fi
      printf '[FAIL] Merge commit %s has a non-standard header (expected standard Git merge header or Conventional Commit):\n  %s\n' \
        "$short_sha" "$header" >&2
      return 1
    fi
    validate_message "$full_message" "Merge commit $short_sha"
    return $?
  fi

  validate_message "$full_message" "Commit $short_sha"
}

validate_range() {
  rev_range="$1"

  if ! commits="$(git rev-list "$rev_range")"; then
    printf '[FAIL] Failed to list commits for range: %s\n' "$rev_range" >&2
    return 1
  fi

  if [ -z "$commits" ]; then
    printf '[OK] No commits found in range %s.\n' "$rev_range"
    return 0
  fi

  failures=0
  checked=0

  for sha in $commits; do
    checked=$((checked + 1))
    if ! validate_commit_sha "$sha"; then
      failures=$((failures + 1))
      printf '\n' >&2
    fi
  done

  if [ "$failures" -gt 0 ]; then
    printf '[FAIL] %d of %d commit(s) in %s failed Conventional Commits validation.\n' \
      "$failures" "$checked" "$rev_range" >&2
    return 1
  fi

  printf '[OK] All %d commit(s) in %s follow Conventional Commits 1.0.0.\n' \
    "$checked" "$rev_range"
  return 0
}

assert_valid() {
  msg="$1"
  if ! validate_message "$msg" "Self-test" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected valid message to pass (strict=%d): %s\n' "$STRICT_MODE" "$msg" >&2
    return 1
  fi
}

assert_invalid() {
  msg="$1"
  if validate_message "$msg" "Self-test" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected invalid message to fail (strict=%d): %s\n' "$STRICT_MODE" "$msg" >&2
    return 1
  fi
}

run_range_self_test() {
  tmp_repo="$(mktemp -d)"
  trap 'rm -rf "$tmp_repo"' EXIT
  trap 'rm -rf "$tmp_repo"; exit 130' HUP INT TERM
  range_failures=0

  (
    cd "$tmp_repo"
    git init -q
    git config user.name "Self Test"
    git config user.email "selftest@example.com"
    git config commit.gpgsign false

    # Base commit
    printf 'v1\n' >file.txt
    git add file.txt
    git commit -q -m "chore: initial commit"
    base_sha="$(git rev-parse HEAD)"

    # Valid multi-line commit with BREAKING CHANGE footer
    printf 'v2\n' >file.txt
    git add file.txt
    git commit -q -m "feat(api): drop legacy auth" -m "Details about removal." -m "BREAKING CHANGE: legacy token endpoint removed"
    good_bc_sha="$(git rev-parse HEAD)"

    # Valid commit with BREAKING-CHANGE footer
    printf 'v3\n' >file.txt
    git add file.txt
    git commit -q -m "refactor(db): rename column" -m "BREAKING-CHANGE: column renamed"
    good_bc_hyphen_sha="$(git rev-parse HEAD)"

    # Strict range on clean commits should pass
    STRICT_MODE=1
    ALLOW_MERGE_COMMITS=0
    if ! validate_range "${base_sha}..${good_bc_hyphen_sha}" >/dev/null 2>&1; then
      printf '[FAIL] Self-test expected clean strict range with BREAKING CHANGE footers to pass\n' >&2
      exit 1
    fi

    # Commit with malformed BREAKING CHANGE footer should fail in range validation
    printf 'v4\n' >file.txt
    git add file.txt
    git commit -q -m "feat(api): bad footer" -m "breaking change: lowercase footer"
    bad_footer_sha="$(git rev-parse HEAD)"

    if validate_range "${good_bc_hyphen_sha}..${bad_footer_sha}" >/dev/null 2>&1; then
      printf '[FAIL] Self-test expected malformed breaking-change footer in range to fail\n' >&2
      exit 1
    fi

    # Non-merge commit spoofing a standard Git merge header must fail even with --allow-merge-commits
    git checkout -q "$good_bc_sha"
    git checkout -q -b spoof-branch
    printf 'spoof\n' >spoof.txt
    git add spoof.txt
    git commit -q -m "Merge branch 'main'"
    spoof_sha="$(git rev-parse HEAD)"

    STRICT_MODE=1
    ALLOW_MERGE_COMMITS=1
    if validate_range "${good_bc_sha}..${spoof_sha}" >/dev/null 2>&1; then
      printf '[FAIL] Self-test expected non-merge commit with spoofed Merge header to fail\n' >&2
      exit 1
    fi

    # Genuine merge commit with standard Git merge header:
    # - fails in --strict without --allow-merge-commits
    # - passes in --strict with --allow-merge-commits
    git checkout -q "$good_bc_sha"
    git checkout -q -b feature-a
    printf 'a\n' >a.txt
    git add a.txt
    git commit -q -m "feat(a): add feature a"

    git checkout -q "$good_bc_sha"
    git checkout -q -b feature-b
    printf 'b\n' >b.txt
    git add b.txt
    git commit -q -m "feat(b): add feature b"

    git merge -q --no-ff feature-a -m "Merge branch 'feature-a' into feature-b"
    std_merge_sha="$(git rev-parse HEAD)"

    STRICT_MODE=1
    ALLOW_MERGE_COMMITS=0
    if validate_range "${good_bc_sha}..${std_merge_sha}" >/dev/null 2>&1; then
      printf '[FAIL] Self-test expected standard merge commit to fail in strict mode without --allow-merge-commits\n' >&2
      exit 1
    fi

    STRICT_MODE=1
    ALLOW_MERGE_COMMITS=1
    if ! validate_range "${good_bc_sha}..${std_merge_sha}" >/dev/null 2>&1; then
      printf '[FAIL] Self-test expected standard merge commit to pass in strict mode with --allow-merge-commits\n' >&2
      exit 1
    fi

    # Genuine merge commit with arbitrary non-standard header must fail even with --allow-merge-commits
    git checkout -q "$good_bc_sha"
    git checkout -q -b feature-c
    printf 'c\n' >c.txt
    git add c.txt
    git commit -q -m "feat(c): add feature c"

    git merge -q --no-ff feature-a -m "Merge anything casually"
    bad_merge_sha="$(git rev-parse HEAD)"

    STRICT_MODE=1
    ALLOW_MERGE_COMMITS=1
    ALLOW_REVERT_COMMITS=0
    if validate_range "${good_bc_sha}..${bad_merge_sha}" >/dev/null 2>&1; then
      printf '[FAIL] Self-test expected merge commit with arbitrary header to fail even with --allow-merge-commits\n' >&2
      exit 1
    fi

    # GitHub/Git standard Revert "..." commit:
    # - fails in --strict without --allow-revert-commits
    # - passes in --strict with --allow-revert-commits
    git checkout -q "$good_bc_sha"
    git checkout -q -b revert-branch
    printf 'reverted\n' >revert.txt
    git add revert.txt
    git commit -q -m 'Revert "feat(api): drop legacy auth"' -m "This reverts commit ${good_bc_sha}."
    revert_sha="$(git rev-parse HEAD)"

    STRICT_MODE=1
    ALLOW_MERGE_COMMITS=1
    ALLOW_REVERT_COMMITS=0
    if validate_range "${good_bc_sha}..${revert_sha}" >/dev/null 2>&1; then
      printf '[FAIL] Self-test expected Revert commit to fail in strict mode without --allow-revert-commits\n' >&2
      exit 1
    fi

    STRICT_MODE=1
    ALLOW_MERGE_COMMITS=1
    ALLOW_REVERT_COMMITS=1
    if ! validate_range "${good_bc_sha}..${revert_sha}" >/dev/null 2>&1; then
      printf '[FAIL] Self-test expected Revert commit to pass in strict mode with --allow-revert-commits\n' >&2
      exit 1
    fi
  ) || range_failures=1

  rm -rf "$tmp_repo"
  trap - EXIT HUP INT TERM
  return "$range_failures"
}

run_self_test() {
  saved_strict="$STRICT_MODE"
  saved_allow_merges="$ALLOW_MERGE_COMMITS"
  saved_allow_reverts="$ALLOW_REVERT_COMMITS"
  failures=0

  # Default mode: standard Conventional Commits and narrow automatic Git headers pass.
  STRICT_MODE=0
  ALLOW_REVERT_COMMITS=0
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
    "Merge tag 'v0.1.0'" \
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
    "Merge tag 'v0.1.0'" \
    'Revert "feat: old behavior"' \
    'Merge anything' \
    'Revert anything'
  do
    assert_invalid "$header" || failures=$((failures + 1))
  done

  # Strict mode with --allow-revert-commits: GitHub/Git Revert "..." passes, other exemptions still fail.
  STRICT_MODE=1
  ALLOW_REVERT_COMMITS=1
  assert_valid 'Revert "feat: old behavior"' || failures=$((failures + 1))
  assert_valid "$(printf 'Revert "feat(api): drop v1"\n\nThis reverts commit 1234567890abcdef.')" || failures=$((failures + 1))
  assert_invalid 'Revert ""' || failures=$((failures + 1))
  assert_invalid 'Revert anything' || failures=$((failures + 1))
  assert_invalid "Merge branch 'main'" || failures=$((failures + 1))
  ALLOW_REVERT_COMMITS=0

  # Body and BREAKING CHANGE / BREAKING-CHANGE footer validation (strict mode).
  STRICT_MODE=1
  assert_valid "$(printf 'feat(api): drop v1\n\nBREAKING CHANGE: v1 endpoints removed')" || failures=$((failures + 1))
  assert_valid "$(printf 'feat(api): drop v1\n\nBREAKING-CHANGE: v1 endpoints removed')" || failures=$((failures + 1))
  assert_valid "$(printf 'feat(api): drop v1\n\nSome body paragraph.\n\nRefs: #123\nBREAKING CHANGE: v1 endpoints removed')" || failures=$((failures + 1))
  assert_valid "$(printf 'docs(api): note migration\n\nThis is a breaking change for older clients.')" || failures=$((failures + 1))
  assert_valid "$(printf 'feat(api): trailing newline\n\n')" || failures=$((failures + 1))

  assert_invalid "$(printf 'feat(api): missing blank line\nBody without blank line')" || failures=$((failures + 1))
  assert_invalid "$(printf 'feat(api): missing blank line\nBREAKING CHANGE: no blank line')" || failures=$((failures + 1))
  assert_invalid "$(printf 'feat(api): glued footer\n\nBody paragraph.\nBREAKING CHANGE: glued to body')" || failures=$((failures + 1))
  assert_invalid "$(printf 'feat(api): lowercase footer\n\nbreaking change: lowercase')" || failures=$((failures + 1))
  assert_invalid "$(printf 'feat(api): mixed case footer\n\nBreaking-Change: mixed case')" || failures=$((failures + 1))
  assert_invalid "$(printf 'feat(api): missing space\n\nBREAKING CHANGE:no space')" || failures=$((failures + 1))
  assert_invalid "$(printf 'feat(api): empty description\n\nBREAKING CHANGE:   ')" || failures=$((failures + 1))
  assert_invalid "$(printf 'feat(api): bad separator\n\nBREAKING CHANGE #123')" || failures=$((failures + 1))
  assert_invalid "$(printf 'feat(api): underscore token\n\nBREAKING_CHANGE: underscore')" || failures=$((failures + 1))

  # Range and merge-commit self-tests using an isolated temporary Git repository.
  if ! run_range_self_test; then
    failures=$((failures + 1))
  fi

  STRICT_MODE="$saved_strict"
  ALLOW_MERGE_COMMITS="$saved_allow_merges"
  ALLOW_REVERT_COMMITS="$saved_allow_reverts"

  if [ "$failures" -gt 0 ]; then
    printf '[FAIL] %d self-test case(s) failed.\n' "$failures" >&2
    return 1
  fi

  printf '[OK] All Conventional Commits self-test cases passed.\n'
  return 0
}

while [ $# -gt 0 ]; do
  case "$1" in
    -h|--help)
      print_usage
      exit 0
      ;;
    --strict)
      STRICT_MODE=1
      shift
      ;;
    --allow-merge-commits)
      ALLOW_MERGE_COMMITS=1
      shift
      ;;
    --allow-revert-commits)
      ALLOW_REVERT_COMMITS=1
      shift
      ;;
    --)
      shift
      if [ $# -ne 1 ]; then
        print_usage
        exit 1
      fi
      if [ -f "$1" ]; then
        validate_file "$1"
      else
        validate_message "$1" "Message"
      fi
      exit $?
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
  stdin_message="$(cat)"
  validate_message "$stdin_message" "Commit message"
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
    validate_message "$2" "Message"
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
    if [ -f "$1" ]; then
      validate_file "$1"
    else
      validate_message "$1" "Message"
    fi
    ;;
esac
