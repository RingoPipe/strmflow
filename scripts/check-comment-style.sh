#!/bin/sh
# Zero-dependency POSIX shell validator for comment style in pull request diffs.
#
# Inspects added lines across src/, web/src/, and tests/ and rejects:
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
#   scripts/check-comment-style.sh --self-test
#   git diff -U0 main...HEAD -- src web/src tests | scripts/check-comment-style.sh

set -eu

TAB="$(printf '\t')"

print_usage() {
  cat >&2 <<'EOF'
Usage:
  check-comment-style.sh --range <base..head|base...head>
  check-comment-style.sh --diff-file <path>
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
  trap 'rm -f "$tmp_file"' EXIT HUP INT TERM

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
  *)
    if [ $# -ne 1 ]; then
      print_usage
      exit 1
    fi
    validate_range "$1"
    ;;
esac
