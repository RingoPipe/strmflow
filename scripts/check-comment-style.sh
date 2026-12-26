#!/bin/sh
# Zero-dependency POSIX shell validator for comment style in pull request diffs
# and full-tree repository scans.
#
# Inspects source files across src/, web/src/, and tests/ and rejects:
#   1. Decorative ASCII banners (6+ repeated =, -, ─, ━, ═)
#   2. Numbered-step prefixes (// Step N, // Phase N, // Stage N, // 1.)
#   3. Redundant JSX section comments ({/* ... */})
#   4. Trailing exclamation punctuation (! or ！) on comment lines
#
# Exemptions:
#   - Rust inner doc comments (//!)
#   - Boolean negation operators inside comments (e.g. !drive_lock_held, !changed_during_1b)
#   - Non-comment code lines (macros, non-null assertions, string literals)
#
# Usage:
#   scripts/check-comment-style.sh --range <base..head|base...head>
#   scripts/check-comment-style.sh --diff-file <path>
#   scripts/check-comment-style.sh --prod
#   scripts/check-comment-style.sh --all [--max-violations <N>]
#   scripts/check-comment-style.sh --self-test
#   git diff -U0 main...HEAD -- src web/src tests | scripts/check-comment-style.sh

set -eu

TAB="$(printf '\t')"

print_usage() {
  cat >&2 <<'EOF'
Usage:
  check-comment-style.sh --range <base..head|base...head>
  check-comment-style.sh --diff-file <path>
  check-comment-style.sh --prod
  check-comment-style.sh --all [--max-violations <N>]
  check-comment-style.sh --self-test
  git diff -U0 <range> -- src web/src tests | check-comment-style.sh
EOF
}

print_guidance() {
  cat >&2 <<'EOF'
Comment style guidelines:
  - Keep comments concise and explain "why" (invariants, lock ordering, security boundaries).
  - Do not add decorative ASCII banners (======, ------, ──────, ━━━━━━, ══════).
  - Do not add numbered-step narration (// Step 1, // Phase 2, // Stage 3, // 1. ...).
  - Do not add redundant JSX section labels ({/* ... */}).
  - Do not end comments with exclamation marks (! or ！).
EOF
}

is_scoped_source_file() {
  file_path="$1"
  case "$file_path" in
    src/*|web/src/*|tests/*)
      ;;
    *)
      return 1
      ;;
  esac

  case "$file_path" in
    *.rs|*.ts|*.tsx|*.js|*.jsx)
      return 0
      ;;
    *)
      return 1
      ;;
  esac
}

is_prod_source_file() {
  file_path="$1"
  if ! is_scoped_source_file "$file_path"; then
    return 1
  fi

  case "$file_path" in
    tests/*|*/tests/*|*/tests.rs|*/unit_tests/*|*/__tests__/*|web/src/test/*|*.test.*|*.spec.*)
      return 1
      ;;
  esac

  return 0
}

is_non_negative_int() {
  case "$1" in
    ''|*[!0-9]*)
      return 1
      ;;
    *)
      return 0
      ;;
  esac
}

# Extracts added lines from unified diff as: <file_path><TAB><line_no><TAB><content>
extract_added_lines() {
  awk '
    /^\+\+\+ \/dev\/null$/ {
      file = ""
      next
    }
    /^\+\+\+ b\// {
      file = substr($0, 7)
      sub(/\r$/, "", file)
      next
    }
    /^\+\+\+ / {
      file = substr($0, 5)
      sub(/\r$/, "", file)
      next
    }
    /^@@ / {
      hunk = $0
      sub(/^@@ -[0-9]+(,[0-9]+)? \+/, "", hunk)
      sub(/[^0-9].*$/, "", hunk)
      line_no = hunk + 0
      next
    }
    /^\+/ && !/^\+\+\+/ {
      if (file != "") {
        content = substr($0, 2)
        sub(/\r$/, "", content)
        printf "%s\t%d\t%s\n", file, line_no, content
      }
      line_no++
      next
    }
    /^ / {
      line_no++
      next
    }
  '
}

check_line() {
  file_path="$1"
  line_no="$2"
  content="$3"

  if ! is_scoped_source_file "$file_path"; then
    return 0
  fi

  # Strip leading spaces and tabs using pure POSIX parameter expansion.
  trimmed="$content"
  while :; do
    case "$trimmed" in
      ' '*) trimmed="${trimmed# }" ;;
      "$TAB"*) trimmed="${trimmed#"$TAB"}" ;;
      *) break ;;
    esac
  done

  if [ -z "$trimmed" ]; then
    return 0
  fi

  # Exempt Rust inner doc comments (//!).
  case "$trimmed" in
    '//! '*) return 0 ;;
    '//!'*) return 0 ;;
  esac

  line_failed=0

  # Rule 3: Redundant JSX section comments ({/* ... */}).
  case "$file_path" in
    *.tsx|*.jsx)
      if printf '%s\n' "$trimmed" | grep -Eq -- '\{[[:space:]]*/\*'; then
        printf '[FAIL] %s:%s: redundant JSX section comment: %s\n' \
          "$file_path" "$line_no" "$trimmed" >&2
        line_failed=1
      fi
      ;;
  esac

  is_line_comment=0
  is_block_comment=0
  case "$trimmed" in
    '//'*)
      is_line_comment=1
      ;;
    '/*'*)
      is_block_comment=1
      ;;
    '*'|'* '*|'*'"$TAB"*)
      is_block_comment=1
      ;;
  esac

  if [ "$is_line_comment" -eq 0 ] && [ "$is_block_comment" -eq 0 ]; then
    return "$line_failed"
  fi

  # Rule 1: Decorative ASCII banners (6+ repeated banner chars).
  if printf '%s\n' "$trimmed" | grep -Eq -- '(=|-|─|━|═){6,}'; then
    printf '[FAIL] %s:%s: decorative ASCII banner comment: %s\n' \
      "$file_path" "$line_no" "$trimmed" >&2
    line_failed=1
  fi

  # Rule 2: Numbered-step prefixes (// Step N, // Phase N, // Stage N, // 1.).
  if [ "$is_line_comment" -eq 1 ]; then
    if printf '%s\n' "$trimmed" | grep -Eq -- '^//[[:space:]]*([Ss][Tt][Ee][Pp]|[Pp][Hh][Aa][Ss][Ee]|[Ss][Tt][Aa][Gg][Ee])[[:space:]]+[0-9]+[[:space:]]*([:.(-]|$)'; then
      printf '[FAIL] %s:%s: numbered-step comment prefix: %s\n' \
        "$file_path" "$line_no" "$trimmed" >&2
      line_failed=1
    elif printf '%s\n' "$trimmed" | grep -Eq -- '^//[[:space:]]*[0-9]+\.([[:space:]]|$)'; then
      printf '[FAIL] %s:%s: numbered-step comment prefix: %s\n' \
        "$file_path" "$line_no" "$trimmed" >&2
      line_failed=1
    fi
  fi

  # Rule 4: Trailing exclamation punctuation (! or ！) on comment lines.
  # Strip optional closing block-comment delimiter (*/) before checking trailing punctuation.
  check_excl="$trimmed"
  if [ "$is_block_comment" -eq 1 ]; then
    check_excl="$(printf '%s\n' "$trimmed" | sed 's/[[:space:]]*\*\/[[:space:]]*$//')"
  fi
  if printf '%s\n' "$check_excl" | grep -Eq -- '(!|！)[[:space:]]*$'; then
    printf '[FAIL] %s:%s: trailing exclamation punctuation in comment: %s\n' \
      "$file_path" "$line_no" "$trimmed" >&2
    line_failed=1
  fi

  return "$line_failed"
}

validate_diff_stream() {
  label="${1:-diff}"
  tmp_file="$(mktemp)"
  trap 'rm -f "$tmp_file"' EXIT
  trap 'rm -f "$tmp_file"; exit 130' HUP INT TERM

  extract_added_lines >"$tmp_file"

  failures=0
  checked=0

  while IFS="$TAB" read -r file_path line_no line_content; do
    if [ -z "$file_path" ]; then
      continue
    fi
    if ! is_scoped_source_file "$file_path"; then
      continue
    fi
    checked=$((checked + 1))
    if ! check_line "$file_path" "$line_no" "$line_content"; then
      failures=$((failures + 1))
    fi
  done <"$tmp_file"

  rm -f "$tmp_file"
  trap - EXIT HUP INT TERM

  if [ "$failures" -gt 0 ]; then
    printf '\n[FAIL] Comment style check found %d violating line(s) across %d added line(s) in %s.\n\n' \
      "$failures" "$checked" "$label" >&2
    print_guidance
    return 1
  fi

  printf '[OK] Comment style check passed (%d added line(s) inspected in %s).\n' \
    "$checked" "$label"
  return 0
}

validate_range() {
  rev_range="$1"

  # Verify the revision range is valid before streaming diff output.
  if ! git diff --name-only "$rev_range" -- >/dev/null 2>&1; then
    printf '[FAIL] Invalid git diff range: %s\n' "$rev_range" >&2
    return 1
  fi

  git diff --unified=0 --no-color --no-ext-diff --diff-filter=AMCR "$rev_range" -- src web/src tests \
    | validate_diff_stream "range $rev_range"
}

validate_diff_file() {
  diff_path="$1"

  if [ ! -f "$diff_path" ] || [ ! -r "$diff_path" ]; then
    printf '[FAIL] Diff file not found or not readable: %s\n' "$diff_path" >&2
    return 1
  fi

  validate_diff_stream "file $diff_path" <"$diff_path"
}

validate_tree() {
  scan_mode="$1"
  max_violations="$2"

  if ! is_non_negative_int "$max_violations"; then
    printf '[FAIL] --max-violations requires a non-negative integer, got: %s\n' "$max_violations" >&2
    return 1
  fi

  if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    printf '[FAIL] Full-tree scan must be run inside a git work tree.\n' >&2
    return 1
  fi

  raw_list_file="$(mktemp)"
  list_file="$(mktemp)"
  err_file="$(mktemp)"
  trap 'rm -f "$raw_list_file" "$list_file" "$err_file"' EXIT
  trap 'rm -f "$raw_list_file" "$list_file" "$err_file"; exit 130' HUP INT TERM

  git ls-files -- src web/src tests >"$raw_list_file"
  while IFS= read -r file_path; do
    if [ -z "$file_path" ] || [ ! -f "$file_path" ]; then
      continue
    fi
    if [ "$scan_mode" = "prod" ]; then
      if is_prod_source_file "$file_path"; then
        printf '%s\n' "$file_path"
      fi
    else
      if is_scoped_source_file "$file_path"; then
        printf '%s\n' "$file_path"
      fi
    fi
  done <"$raw_list_file" >"$list_file"

  # Single-pass POSIX awk scanner: pre-filters candidate comment lines before
  # checking rules, using octal escapes and repeated groups for portability
  # across gawk, mawk, and BSD awk.
  summary="$(awk -v list_path="$list_file" -v err_path="$err_file" '
    BEGIN {
      b = "(=|-|\342\224\200|\342\224\201|\342\225\220)"
      banner_re = b b b b b b
      step_re = "^//[ \t]*([Ss][Tt][Ee][Pp]|[Pp][Hh][Aa][Ss][Ee]|[Ss][Tt][Aa][Gg][Ee])[ \t]+[0-9]+[ \t]*([:.(-]|$)"
      num_re = "^//[ \t]*[0-9]+\\.([ \t]|$)"
      excl_re = "(!|\357\274\201)[ \t]*$"

      files_checked = 0
      lines_checked = 0
      failures = 0

      while ((getline file_path < list_path) > 0) {
        files_checked++
        is_jsx = (file_path ~ /\.(tsx|jsx)$/)
        line_no = 0
        while ((rc = (getline content < file_path)) > 0) {
          line_no++
          lines_checked++

          sub(/\r$/, "", content)
          trimmed = content
          sub(/^[ \t]+/, "", trimmed)
          if (trimmed == "") {
            continue
          }

          # Fast pre-filter: skip lines that cannot start a comment or contain JSX comments.
          c1 = substr(trimmed, 1, 1)
          if (c1 != "/" && c1 != "*") {
            if (!is_jsx || index(trimmed, "/*") == 0) {
              continue
            }
          }

          # Exempt Rust inner doc comments (//!).
          if (substr(trimmed, 1, 3) == "//!") {
            continue
          }

          line_failed = 0

          # Rule 3: Redundant JSX section comments ({/* ... */}).
          if (is_jsx && trimmed ~ /\{[ \t]*\/\*/) {
            printf "[FAIL] %s:%d: redundant JSX section comment: %s\n", file_path, line_no, trimmed > err_path
            line_failed = 1
          }

          is_line_comment = (substr(trimmed, 1, 2) == "//")
          is_block_comment = (substr(trimmed, 1, 2) == "/*" || trimmed == "*" || substr(trimmed, 1, 2) == "* " || substr(trimmed, 1, 2) == "*\t")

          if (is_line_comment || is_block_comment) {
            # Rule 1: Decorative ASCII banners (6+ repeated banner chars).
            if (trimmed ~ banner_re) {
              printf "[FAIL] %s:%d: decorative ASCII banner comment: %s\n", file_path, line_no, trimmed > err_path
              line_failed = 1
            }

            # Rule 2: Numbered-step prefixes (// Step N, // Phase N, // Stage N, // 1.).
            if (is_line_comment) {
              if (trimmed ~ step_re || trimmed ~ num_re) {
                printf "[FAIL] %s:%d: numbered-step comment prefix: %s\n", file_path, line_no, trimmed > err_path
                line_failed = 1
              }
            }

            # Rule 4: Trailing exclamation punctuation (! or ！) on comment lines.
            check_excl = trimmed
            if (is_block_comment) {
              sub(/[ \t]*\*\/[ \t]*$/, "", check_excl)
            }
            if (check_excl ~ excl_re) {
              printf "[FAIL] %s:%d: trailing exclamation punctuation in comment: %s\n", file_path, line_no, trimmed > err_path
              line_failed = 1
            }
          }

          if (line_failed) {
            failures++
          }
        }
        close(file_path)
      }
      close(list_path)
      close(err_path)
      printf "%d\t%d\t%d\n", files_checked, lines_checked, failures
    }
  ')"

  IFS="$TAB" read -r files_checked lines_checked failures <<EOF
$summary
EOF

  if [ "$scan_mode" = "prod" ]; then
    scope_label="production tree"
  else
    scope_label="repository tree"
  fi

  if [ "$failures" -gt "$max_violations" ]; then
    cat "$err_file" >&2
    printf '\n[FAIL] Comment style check found %d violating line(s) (max allowed: %d) across %d file(s) (%d line(s) inspected) in %s.\n\n' \
      "$failures" "$max_violations" "$files_checked" "$lines_checked" "$scope_label" >&2
    print_guidance
    rm -f "$raw_list_file" "$list_file" "$err_file"
    trap - EXIT HUP INT TERM
    return 1
  fi

  rm -f "$raw_list_file" "$list_file" "$err_file"
  trap - EXIT HUP INT TERM

  if [ "$max_violations" -gt 0 ]; then
    printf '[OK] Comment style check passed (%d violating line(s) <= max %d across %d file(s), %d line(s) inspected in %s).\n' \
      "$failures" "$max_violations" "$files_checked" "$lines_checked" "$scope_label"
  else
    printf '[OK] Comment style check passed (0 violations across %d file(s), %d line(s) inspected in %s).\n' \
      "$files_checked" "$lines_checked" "$scope_label"
  fi
  return 0
}

assert_line_passes() {
  file_path="$1"
  line_content="$2"
  if ! check_line "$file_path" "1" "$line_content" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected line to pass (%s): %s\n' "$file_path" "$line_content" >&2
    return 1
  fi
}

assert_line_fails() {
  file_path="$1"
  line_content="$2"
  if check_line "$file_path" "1" "$line_content" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected line to fail (%s): %s\n' "$file_path" "$line_content" >&2
    return 1
  fi
}

run_self_test() {
  failures=0

  # Valid comments and code lines that MUST pass:
  assert_line_passes "src/engine/full_sync_exec.rs" "    // Lock ordering: acquire strm_dir_locks before drive_locks when !drive_lock_held." || failures=$((failures + 1))
  assert_line_passes "src/engine/tree_pull.rs" "    // Commit atomically when !changed_during_1b holds." || failures=$((failures + 1))
  assert_line_passes "src/lib.rs" "//! Module-level Rust inner doc comment!" || failures=$((failures + 1))
  assert_line_passes "src/lib.rs" "//! ============================================================================" || failures=$((failures + 1))
  assert_line_passes "src/api/system.rs" "    // Fails closed if auth.api_token is empty." || failures=$((failures + 1))
  assert_line_passes "src/api/system.rs" "    assert!(!token.is_empty());" || failures=$((failures + 1))
  assert_line_passes "web/src/utils/streamCalibration.ts" "// Tree-list streams (files.list)" || failures=$((failures + 1))
  assert_line_passes "web/src/utils/streamCalibration.ts" "// 1.5x headroom factor for multi-project pools" || failures=$((failures + 1))
  assert_line_passes "web/src/App.tsx" "const el = ref.current!;" || failures=$((failures + 1))
  assert_line_passes "src/api/system.rs" "    let s = \"a${TAB}------\";" || failures=$((failures + 1))
  assert_line_passes "src/api/system.rs" "    let msg = \"a${TAB}done!\";" || failures=$((failures + 1))
  assert_line_passes "src/engine/tree_pull.rs" "    // Phase 1 renames temporary files before publishing." || failures=$((failures + 1))
  assert_line_passes "docs/notes.md" "// Step 1: outside scoped directories!" || failures=$((failures + 1))

  # Invalid comments that MUST fail:
  assert_line_fails "src/api/filemanager.rs" "// ============================================================================" || failures=$((failures + 1))
  assert_line_fails "src/api/tasks.rs" "// ---------------- Sync Tasks ----------------" || failures=$((failures + 1))
  assert_line_fails "src/api/tasks.rs" "// ──────── Section ────────" || failures=$((failures + 1))
  assert_line_fails "src/api/tasks.rs" "// ━━━━━━ Section ━━━━━━" || failures=$((failures + 1))
  assert_line_fails "src/api/tasks.rs" "// ══════ Section ══════" || failures=$((failures + 1))
  assert_line_fails "src/models/sa.rs" "    // Step 1: initialize" || failures=$((failures + 1))
  assert_line_fails "src/models/sa.rs" "    // Phase 2 - revoke permissions" || failures=$((failures + 1))
  assert_line_fails "src/models/sa.rs" "    // Phase 2: revoke permissions" || failures=$((failures + 1))
  assert_line_fails "src/models/sa.rs" "    // Stage 3: cleanup" || failures=$((failures + 1))
  assert_line_fails "src/models/sa.rs" "    // Stage 3" || failures=$((failures + 1))
  assert_line_fails "web/src/utils/streamCalibration.ts" "// 1. Tree-list streams" || failures=$((failures + 1))
  assert_line_fails "tests/integration.rs" "    // 2. Verify database state" || failures=$((failures + 1))
  assert_line_fails "web/src/App.tsx" "      {/* Top navigation bar */}" || failures=$((failures + 1))
  assert_line_fails "src/engine/tree_pull.rs" "    // Never skip this check!" || failures=$((failures + 1))
  assert_line_fails "src/engine/incremental.rs" "    // 必须保留此检查！" || failures=$((failures + 1))
  assert_line_fails "web/src/App.tsx" "  /* Do not remove! */" || failures=$((failures + 1))
  assert_line_fails "web/src/App.tsx" "  *${TAB}Do not remove!" || failures=$((failures + 1))

  # Verify diff parser extracts exact file paths and line numbers:
  sample_diff="$(cat <<'EOF'
diff --git a/src/example.rs b/src/example.rs
index 1111111..2222222 100644
--- a/src/example.rs
+++ b/src/example.rs
@@ -10,0 +11,2 @@ fn demo() {
+    // Valid invariant mentioning !drive_lock_held
+    // Step 1: bad comment
EOF
)"
  if printf '%s\n' "$sample_diff" | validate_diff_stream "self-test-diff" >/dev/null 2>&1; then
    printf '[FAIL] Self-test expected synthetic diff violation to fail\n' >&2
    failures=$((failures + 1))
  fi

  err_out="$(printf '%s\n' "$sample_diff" | validate_diff_stream "self-test-diff" 2>&1 || true)"
  case "$err_out" in
    *'src/example.rs:12:'*)
      ;;
    *)
      printf '[FAIL] Self-test expected exact file:line (src/example.rs:12:), got:\n%s\n' "$err_out" >&2
      failures=$((failures + 1))
      ;;
  esac

  # Verify --prod, --all, and --max-violations on a temporary git fixture:
  tmp_repo="$(mktemp -d)"
  trap 'rm -rf "$tmp_repo"' EXIT
  trap 'rm -rf "$tmp_repo"; exit 130' HUP INT TERM
  mkdir -p "$tmp_repo/src/mod/tests" "$tmp_repo/src/unit_tests" "$tmp_repo/web/src" "$tmp_repo/tests"

  cat >"$tmp_repo/src/clean.rs" <<'EOF'
//! Module doc comment!
//! ============================================================================
// Lock ordering: acquire strm_dir_locks before drive_locks when !drive_lock_held.
fn ok() {
    assert!(true);
}
EOF

  cat >"$tmp_repo/web/src/Clean.tsx" <<'EOF'
// Tree-list streams (files.list)
export const el = ref.current!;
EOF

  cat >"$tmp_repo/tests/legacy.rs" <<'EOF'
// ============================================================================
// Step 1: legacy test comment
EOF

  cat >"$tmp_repo/src/mod/tests/unit.rs" <<'EOF'
// Never skip this check!
EOF

  cat >"$tmp_repo/src/mod/tests.rs" <<'EOF'
// 必须保留此检查！
EOF

  cat >"$tmp_repo/src/unit_tests/helper.rs" <<'EOF'
// 1. Legacy numbered helper comment
EOF

  cat >"$tmp_repo/web/src/App.test.tsx" <<'EOF'
export const view = <div>{/* Legacy JSX comment */}</div>;
EOF

  (
    cd "$tmp_repo"
    git init -q
    git add src web/src tests
  )

  if ! ( cd "$tmp_repo" && validate_tree "prod" 0 >/dev/null 2>&1 ); then
    printf '[FAIL] Self-test expected --prod to pass on clean production fixture\n' >&2
    failures=$((failures + 1))
  fi

  if ! ( cd "$tmp_repo" && validate_tree "all" 6 >/dev/null 2>&1 ); then
    printf '[FAIL] Self-test expected --all --max-violations 6 to pass on 6-violation fixture\n' >&2
    failures=$((failures + 1))
  fi

  if ( cd "$tmp_repo" && validate_tree "all" 5 >/dev/null 2>&1 ); then
    printf '[FAIL] Self-test expected --all --max-violations 5 to fail on 6-violation fixture\n' >&2
    failures=$((failures + 1))
  fi

  if ( cd "$tmp_repo" && validate_tree "all" 0 >/dev/null 2>&1 ); then
    printf '[FAIL] Self-test expected --all (default max 0) to fail on 6-violation fixture\n' >&2
    failures=$((failures + 1))
  fi

  cat >"$tmp_repo/src/bad_prod.rs" <<'EOF'
// Step 1: production violation
EOF
  (
    cd "$tmp_repo"
    git add src/bad_prod.rs
  )

  if ( cd "$tmp_repo" && validate_tree "prod" 0 >/dev/null 2>&1 ); then
    printf '[FAIL] Self-test expected --prod to fail when production file has a violation\n' >&2
    failures=$((failures + 1))
  fi

  prod_err="$( ( cd "$tmp_repo" && validate_tree "prod" 0 ) 2>&1 || true )"
  case "$prod_err" in
    *'src/bad_prod.rs:1:'*)
      ;;
    *)
      printf '[FAIL] Self-test expected --prod output to include src/bad_prod.rs:1:, got:\n%s\n' "$prod_err" >&2
      failures=$((failures + 1))
      ;;
  esac

  if ! ( cd "$tmp_repo" && validate_tree "all" 7 >/dev/null 2>&1 ); then
    printf '[FAIL] Self-test expected --all --max-violations 7 to pass on 7-violation fixture\n' >&2
    failures=$((failures + 1))
  fi

  if ( cd "$tmp_repo" && validate_tree "all" 6 >/dev/null 2>&1 ); then
    printf '[FAIL] Self-test expected --all --max-violations 6 to fail on 7-violation fixture\n' >&2
    failures=$((failures + 1))
  fi

  if is_non_negative_int "-1" || is_non_negative_int "abc" || is_non_negative_int ""; then
    printf '[FAIL] Self-test expected invalid --max-violations values to be rejected\n' >&2
    failures=$((failures + 1))
  fi

  rm -rf "$tmp_repo"
  trap - EXIT HUP INT TERM

  if [ "$failures" -gt 0 ]; then
    printf '[FAIL] %d comment-style self-test case(s) failed.\n' "$failures" >&2
    return 1
  fi

  printf '[OK] All comment-style self-test cases passed.\n'
  return 0
}

if [ $# -eq 0 ]; then
  if [ -t 0 ]; then
    print_usage
    exit 1
  fi
  validate_diff_stream "stdin"
  exit $?
fi

case "$1" in
  -h|--help)
    print_usage
    exit 0
    ;;
  --range)
    if [ $# -ne 2 ]; then
      print_usage
      exit 1
    fi
    validate_range "$2"
    ;;
  --diff-file)
    if [ $# -ne 2 ]; then
      print_usage
      exit 1
    fi
    validate_diff_file "$2"
    ;;
  --self-test)
    if [ $# -ne 1 ]; then
      print_usage
      exit 1
    fi
    run_self_test
    ;;
  --prod)
    if [ $# -ne 1 ]; then
      print_usage
      exit 1
    fi
    validate_tree "prod" 0
    ;;
  --all)
    if [ $# -eq 1 ]; then
      validate_tree "all" 0
    elif [ $# -eq 3 ] && [ "$2" = "--max-violations" ]; then
      validate_tree "all" "$3"
    else
      print_usage
      exit 1
    fi
    ;;
  --max-violations)
    if [ $# -eq 3 ] && [ "$3" = "--all" ]; then
      validate_tree "all" "$2"
    else
      printf '[FAIL] --max-violations is only supported with --all.\n' >&2
      print_usage
      exit 1
    fi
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
    validate_range "$1"
    ;;
esac
