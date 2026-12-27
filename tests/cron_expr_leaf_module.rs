use chrono::{Local, TimeZone};
use std::path::Path;

#[test]
fn cron_expr_leaf_module_validates_and_matches_expressions() {
    let valid = [
        "0 3 * * *",
        "*/15 0-6 * * 1-5",
        "5/20 10 * * *",
        "0,30 8-18/2 1,15 1-12 0,7",
        "0 0 1 1 1-7",
    ];
    for expr in valid {
        assert!(
            strmflow::cron_expr::validate_cron_expr(expr).is_ok(),
            "expected valid cron expression: {expr}"
        );
        assert!(
            strmflow::workflow::validate_cron_expr(expr).is_ok(),
            "expected compatibility re-export to accept valid cron expression: {expr}"
        );
    }

    let invalid = [
        ("", "5 段"),
        ("0 3 * *", "5 段"),
        ("0 3 * * * *", "5 段"),
        ("*/0 * * * *", "Cron 步长不能为 0"),
        ("*/abc * * * *", "Cron 步长格式无效"),
        ("61 * * * *", "Cron 数值超出允许区间"),
        ("0 24 * * *", "Cron 数值超出允许区间"),
        ("0 0 0 * *", "Cron 数值超出允许区间"),
        ("0 0 * 13 *", "Cron 数值超出允许区间"),
        ("10-5 * * * *", "Cron 范围超出允许区间"),
        ("0,,5 * * * *", "Cron 字段存在空项"),
        ("+5 * * * *", "Cron 数值格式无效"),
        ("*/+2 * * * *", "Cron 步长格式无效"),
    ];
    for (expr, expected_substr) in invalid {
        let leaf_err = strmflow::cron_expr::validate_cron_expr(expr)
            .expect_err(&format!("expected invalid cron expression: {expr}"))
            .to_string();
        let compat_err = strmflow::workflow::validate_cron_expr(expr)
            .expect_err(&format!(
                "expected compatibility re-export to reject invalid cron expression: {expr}"
            ))
            .to_string();
        assert!(
            leaf_err.contains(expected_substr),
            "unexpected error for {expr:?}: {leaf_err}"
        );
        assert_eq!(leaf_err, compat_err);
    }

    // Sunday 2026-12-06 03:00 local time
    let sunday = Local
        .with_ymd_and_hms(2026, 12, 6, 3, 0, 0)
        .single()
        .expect("construct local Sunday timestamp");
    // Monday 2026-12-07 09:15 local time
    let monday = Local
        .with_ymd_and_hms(2026, 12, 7, 9, 15, 0)
        .single()
        .expect("construct local Monday timestamp");

    let cases = [
        ("0 3 * * *", &sunday, true),
        ("0 3 * * 0", &sunday, true),
        ("0 3 * * 7", &sunday, true),
        ("0 4 * * *", &sunday, false),
        ("0 3 * * 1-5", &sunday, false),
        ("*/15 9 * * 1-5", &monday, true),
        ("15 9 7 12 1", &monday, true),
        ("15 9 7 12 0", &monday, false),
    ];

    for (expr, dt, expected) in cases {
        let leaf_res = strmflow::cron_expr::cron_matches_local(expr, dt)
            .expect("leaf cron_matches_local should succeed for valid expr");
        let compat_res = strmflow::workflow::cron_matches_local(expr, dt)
            .expect("compat cron_matches_local should succeed for valid expr");
        assert_eq!(leaf_res, expected, "mismatch for {expr:?} at {dt}");
        assert_eq!(leaf_res, compat_res);
    }
}

#[test]
fn cron_expr_dos_bounds_overflow_and_calendar_edge_cases() {
    // Expressions exceeding MAX_CRON_EXPR_LEN or MAX_CRON_FIELD_PARTS must fail closed.
    let oversized_expr = format!(
        "{}0 3 * * *",
        " ".repeat(strmflow::cron_expr::MAX_CRON_EXPR_LEN)
    );
    let len_err = strmflow::cron_expr::validate_cron_expr(&oversized_expr)
        .expect_err("oversized cron expression must be rejected")
        .to_string();
    assert!(
        len_err.contains("长度超过上限"),
        "unexpected length bound error: {len_err}"
    );
    assert_eq!(
        len_err,
        strmflow::workflow::validate_cron_expr(&oversized_expr)
            .expect_err("compat re-export must reject oversized cron expression")
            .to_string()
    );

    let too_many_parts = vec!["0"; strmflow::cron_expr::MAX_CRON_FIELD_PARTS + 1].join(",");
    let parts_expr = format!("{too_many_parts} * * * *");
    let parts_err = strmflow::cron_expr::validate_cron_expr(&parts_expr)
        .expect_err("cron field exceeding MAX_CRON_FIELD_PARTS must be rejected")
        .to_string();
    assert!(
        parts_err.contains("项数超过上限"),
        "unexpected field parts bound error: {parts_err}"
    );

    // u32 overflow in step, value, or range must fail cleanly without panicking.
    for overflow_expr in [
        "*/4294967296 * * * *",
        "4294967296 * * * *",
        "0-4294967296 * * * *",
    ] {
        assert!(
            strmflow::cron_expr::validate_cron_expr(overflow_expr).is_err(),
            "overflow expression must be rejected: {overflow_expr}"
        );
    }

    // Huge u32::MAX step must not overflow during bitmask expansion.
    let huge_step = format!("59/{} * * * *", u32::MAX);
    let end_of_hour = Local
        .with_ymd_and_hms(2026, 6, 15, 10, 59, 0)
        .single()
        .expect("construct end_of_hour timestamp");
    assert!(
        strmflow::cron_expr::cron_matches_local(&huge_step, &end_of_hour)
            .expect("u32::MAX step should evaluate without overflow")
    );

    // Day-of-week 7 normalization across ranges and steps, plus leap-year Feb 29 matching.
    let leap_day = Local
        .with_ymd_and_hms(2024, 2, 29, 12, 30, 0)
        .single()
        .expect("construct leap day timestamp");
    let non_leap_feb28 = Local
        .with_ymd_and_hms(2025, 2, 28, 12, 30, 0)
        .single()
        .expect("construct non-leap Feb 28 timestamp");
    assert!(
        strmflow::cron_expr::cron_matches_local("30 12 29 2 4", &leap_day).expect("leap day match")
    );
    assert!(
        !strmflow::cron_expr::cron_matches_local("30 12 29 2 *", &non_leap_feb28)
            .expect("non-leap Feb 28 must not match Feb 29")
    );

    let saturday = Local
        .with_ymd_and_hms(2026, 12, 5, 8, 0, 0)
        .single()
        .expect("construct Saturday timestamp");
    assert!(
        strmflow::cron_expr::cron_matches_local("0 8 * * 5-7", &saturday)
            .expect("DOW range 5-7 should match Saturday")
    );
    assert!(
        strmflow::cron_expr::cron_matches_local("0 8 * * 7/2", &saturday)
            .expect("DOW step 7/2 should match Saturday (0,2,4,6)")
    );
}

#[test]
fn cron_expr_module_has_zero_internal_crate_dependencies() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(manifest_dir.join("src/cron_expr.rs"))
        .expect("failed to read src/cron_expr.rs");

    let crate_refs: Vec<(usize, &str)> = src
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains("crate::"))
        .map(|(idx, line)| (idx + 1, line))
        .collect();

    assert!(
        crate_refs.is_empty(),
        "src/cron_expr.rs must be a zero-dependency leaf module with no `crate::` references, found: {crate_refs:?}"
    );
}

#[test]
fn logging_production_code_has_no_workflow_dependency() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let logging_dir = manifest_dir.join("src/logging");
    let entries = std::fs::read_dir(&logging_dir).expect("failed to read src/logging directory");

    let mut checked_files = 0usize;
    let mut workflow_refs: Vec<(String, usize, String)> = Vec::new();

    for entry in entries {
        let path = entry.expect("failed to read src/logging entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        checked_files += 1;
        let src = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let prod_src = src
            .split_once("#[cfg(test)]\nmod tests")
            .map(|(prod, _)| prod)
            .unwrap_or(&src);
        let rel = path
            .strip_prefix(manifest_dir)
            .unwrap_or(&path)
            .display()
            .to_string();
        for (idx, line) in prod_src.lines().enumerate() {
            if line.contains("crate::workflow") {
                workflow_refs.push((rel.clone(), idx + 1, line.to_string()));
            }
        }
    }

    assert!(
        checked_files > 0,
        "expected at least one .rs file in src/logging"
    );
    assert!(
        workflow_refs.is_empty(),
        "src/logging production code must not depend on `crate::workflow`, found: {workflow_refs:?}"
    );
}
