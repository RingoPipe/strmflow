use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Datelike, Local, Timelike};

/// Maximum accepted byte length for a 5-field cron expression to bound parser work.
pub const MAX_CRON_EXPR_LEN: usize = 512;

/// Maximum comma-separated entries permitted in a single cron field.
pub const MAX_CRON_FIELD_PARTS: usize = 64;

fn parse_ascii_u32(raw: &str) -> Option<u32> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

fn parse_cron_step(part: &str) -> Result<(&str, u32)> {
    let Some((l, r)) = part.split_once('/') else {
        return Ok((part, 1u32));
    };
    let st = parse_ascii_u32(r.trim()).ok_or_else(|| anyhow!("Cron 步长格式无效：'{}'", part))?;
    if st == 0 {
        bail!("Cron 步长不能为 0：'{}'", part);
    }
    Ok((l.trim(), st))
}

const fn normalize_dow(val: u32, is_dow: bool, is_range_end: bool) -> u32 {
    if is_dow && val == 7 {
        if is_range_end {
            6
        } else {
            0
        }
    } else {
        val
    }
}

fn parse_cron_range(
    range_s: &str,
    step: u32,
    min_val: u32,
    max_val: u32,
    is_dow: bool,
    part: &str,
) -> Result<(u32, u32)> {
    if range_s == "*" {
        return Ok((min_val, max_val));
    }
    if let Some((a_s, b_s)) = range_s.split_once('-') {
        let raw_a = parse_ascii_u32(a_s.trim())
            .ok_or_else(|| anyhow!("Cron 范围起始值无效：'{}'", part))?;
        let raw_b = parse_ascii_u32(b_s.trim())
            .ok_or_else(|| anyhow!("Cron 范围结束值无效：'{}'", part))?;
        let a = normalize_dow(raw_a, is_dow, false);
        let b = normalize_dow(raw_b, is_dow, true);
        if a < min_val || b > max_val || a > b {
            bail!(
                "Cron 范围超出允许区间（{}~{}）：'{}'",
                min_val,
                max_val,
                part
            );
        }
        return Ok((a, b));
    }
    let raw_v = parse_ascii_u32(range_s).ok_or_else(|| anyhow!("Cron 数值格式无效：'{}'", part))?;
    let v = normalize_dow(raw_v, is_dow, false);
    if v < min_val || v > max_val {
        bail!(
            "Cron 数值超出允许区间（{}~{}）：'{}'",
            min_val,
            max_val,
            part
        );
    }
    Ok(if step == 1 { (v, v) } else { (v, max_val) })
}

fn parse_cron_field_mask(expr: &str, min_val: u32, max_val: u32, is_dow: bool) -> Result<u64> {
    debug_assert!(max_val < u64::BITS);
    let mut mask = 0u64;
    let mut part_count = 0usize;
    for raw_part in expr.split(',') {
        part_count += 1;
        if part_count > MAX_CRON_FIELD_PARTS {
            bail!(
                "Cron 字段项数超过上限（最多 {} 项）：'{}'",
                MAX_CRON_FIELD_PARTS,
                expr
            );
        }
        let part = raw_part.trim();
        if part.is_empty() {
            bail!("Cron 字段存在空项：'{}'", expr);
        }
        let (range_s, step) = parse_cron_step(part)?;
        let (start, end) = parse_cron_range(range_s, step, min_val, max_val, is_dow, part)?;

        let mut cur = start;
        while cur <= end {
            mask |= 1u64 << cur;
            match cur.checked_add(step) {
                Some(next) if next <= end => cur = next,
                _ => break,
            }
        }
    }
    Ok(mask)
}

#[cfg(test)]
fn parse_cron_field(expr: &str, min_val: u32, max_val: u32, is_dow: bool) -> Result<Vec<u32>> {
    let mask = parse_cron_field_mask(expr, min_val, max_val, is_dow)?;
    Ok((min_val..=max_val)
        .filter(|&v| (mask & (1u64 << v)) != 0)
        .collect())
}

fn parse_cron_fields(expr: &str) -> Result<[u64; 5]> {
    if expr.len() > MAX_CRON_EXPR_LEN {
        bail!("Cron 表达式长度超过上限（最多 {} 字节）", MAX_CRON_EXPR_LEN);
    }
    let mut parts = expr.split_whitespace();
    let (Some(p0), Some(p1), Some(p2), Some(p3), Some(p4), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        bail!("Cron 表达式必须是 5 段（分 时 日 月 周），例如 '0 3 * * *'");
    };
    Ok([
        parse_cron_field_mask(p0, 0, 59, false)?,
        parse_cron_field_mask(p1, 0, 23, false)?,
        parse_cron_field_mask(p2, 1, 31, false)?,
        parse_cron_field_mask(p3, 1, 12, false)?,
        parse_cron_field_mask(p4, 0, 6, true)?,
    ])
}

pub fn validate_cron_expr(expr: &str) -> Result<()> {
    parse_cron_fields(expr)?;
    Ok(())
}

pub fn cron_matches_local(expr: &str, dt: &DateTime<Local>) -> Result<bool> {
    let [mins, hours, doms, months, dows] = parse_cron_fields(expr)?;

    let m = dt.minute();
    let h = dt.hour();
    let dom = dt.day();
    let mon = dt.month();
    let dow = dt.weekday().num_days_from_sunday();

    Ok((mins & (1u64 << m)) != 0
        && (hours & (1u64 << h)) != 0
        && (doms & (1u64 << dom)) != 0
        && (months & (1u64 << mon)) != 0
        && (dows & (1u64 << dow)) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn test_cron_parser_and_matching() {
        assert!(validate_cron_expr("0 3 * * *").is_ok());
        assert!(validate_cron_expr("*/15 0-6 * * 1-5").is_ok());
        assert!(validate_cron_expr("bad cron").is_err());
        let step_err = validate_cron_expr("*/0 * * * *").unwrap_err().to_string();
        assert!(step_err.contains("Cron 步长不能为 0"));
        let bounds_err = validate_cron_expr("61 * * * *").unwrap_err().to_string();
        assert!(bounds_err.contains("Cron 数值超出允许区间"));

        let dt = Local.with_ymd_and_hms(2026, 12, 6, 3, 0, 0).unwrap(); // Sunday 03:00
        assert!(cron_matches_local("0 3 * * *", &dt).unwrap());
        assert!(cron_matches_local("0 3 * * 0", &dt).unwrap());
        assert!(cron_matches_local("0 3 * * 7", &dt).unwrap());
        assert!(!cron_matches_local("0 4 * * *", &dt).unwrap());
        assert!(!cron_matches_local("0 3 * * 1-5", &dt).unwrap());
    }

    #[test]
    fn test_cron_malformed_field_counts_and_syntax_errors() {
        let dt = Local.with_ymd_and_hms(2026, 6, 15, 10, 30, 0).unwrap();

        for wrong_count in ["", "   ", "* * * *", "* * * * * *", "0 3 * * * *"] {
            let v_err = validate_cron_expr(wrong_count).unwrap_err().to_string();
            assert!(
                v_err.contains("必须是 5 段"),
                "unexpected error for {:?}: {}",
                wrong_count,
                v_err
            );
            let m_err = cron_matches_local(wrong_count, &dt)
                .unwrap_err()
                .to_string();
            assert!(m_err.contains("必须是 5 段"));
        }

        for bad_step in [
            "*/abc * * * *",
            "*/ * * * *",
            "*/-2 * * * *",
            "*/2/3 * * * *",
        ] {
            let err = validate_cron_expr(bad_step).unwrap_err().to_string();
            assert!(
                err.contains("Cron 步长格式无效"),
                "expected invalid step error for {:?}, got: {}",
                bad_step,
                err
            );
        }
        assert!(validate_cron_expr("0-10/0 * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 步长不能为 0"));

        assert!(validate_cron_expr("a-5 * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 范围起始值无效"));
        assert!(validate_cron_expr("1-b * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 范围结束值无效"));
        assert!(validate_cron_expr("1-2-3 * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 范围结束值无效"));
        assert!(validate_cron_expr("abc * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 数值格式无效"));

        for empty_item in [",1 * * * *", "1, * * * *", "1,,2 * * * *"] {
            let err = validate_cron_expr(empty_item).unwrap_err().to_string();
            assert!(
                err.contains("Cron 字段存在空项"),
                "expected empty-item error for {:?}, got: {}",
                empty_item,
                err
            );
        }
    }

    #[test]
    fn test_cron_field_bounds_and_reversed_ranges() {
        let out_of_range_single = [
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * 32 * *",
            "* * * 0 *",
            "* * * 13 *",
            "* * * * 8",
        ];
        for expr in out_of_range_single {
            let err = validate_cron_expr(expr).unwrap_err().to_string();
            assert!(
                err.contains("Cron 数值超出允许区间"),
                "expected single-value bounds error for {:?}, got: {}",
                expr,
                err
            );
        }

        let out_of_range_ranges = [
            "10-5 * * * *",
            "0-60 * * * *",
            "* 0-24 * * *",
            "* * 0-5 * *",
            "* * 1-32 * *",
            "* * * 0-6 *",
            "* * * 1-13 *",
            "* * * * 5-3",
            "* * * * 0-8",
        ];
        for expr in out_of_range_ranges {
            let err = validate_cron_expr(expr).unwrap_err().to_string();
            assert!(
                err.contains("Cron 范围超出允许区间"),
                "expected range bounds error for {:?}, got: {}",
                expr,
                err
            );
        }
    }

    #[test]
    fn test_cron_steps_lists_whitespace_dow_and_overflow_safety() {
        // Step from a starting value expands to max_val without panicking on huge steps.
        assert_eq!(
            parse_cron_field("10/15", 0, 59, false).unwrap(),
            vec![10, 25, 40, 55]
        );
        assert_eq!(
            parse_cron_field("30,0,15,15,45", 0, 59, false).unwrap(),
            vec![0, 15, 30, 45]
        );
        assert_eq!(
            parse_cron_field(&format!("0/{}", u32::MAX), 0, 59, false).unwrap(),
            vec![0]
        );
        assert_eq!(
            parse_cron_field(&format!("59/{}", u32::MAX), 0, 59, false).unwrap(),
            vec![59]
        );

        // Day-of-week normalization for 7 as single value, range start, range end, and step base.
        assert_eq!(parse_cron_field("7", 0, 6, true).unwrap(), vec![0]);
        assert_eq!(parse_cron_field("5-7", 0, 6, true).unwrap(), vec![5, 6]);
        assert_eq!(
            parse_cron_field("7-5", 0, 6, true).unwrap(),
            vec![0, 1, 2, 3, 4, 5]
        );
        assert_eq!(
            parse_cron_field("7-7", 0, 6, true).unwrap(),
            vec![0, 1, 2, 3, 4, 5, 6]
        );
        assert_eq!(
            parse_cron_field("0-7", 0, 6, true).unwrap(),
            vec![0, 1, 2, 3, 4, 5, 6]
        );
        assert_eq!(
            parse_cron_field("7/2", 0, 6, true).unwrap(),
            vec![0, 2, 4, 6]
        );

        // Extra tabs and surrounding whitespace between fields are accepted.
        let dt = Local.with_ymd_and_hms(2026, 6, 15, 10, 25, 0).unwrap();
        assert!(cron_matches_local("  10/15\t10   15 6 1  ", &dt).unwrap());
    }

    #[test]
    fn test_cron_boundary_ticks_leap_year_and_dst_wall_clock() {
        // Year-start and year-end boundary ticks.
        let jan1_start = Local.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        assert!(cron_matches_local("0 0 1 1 *", &jan1_start).unwrap());
        assert!(!cron_matches_local("1 0 1 1 *", &jan1_start).unwrap());
        assert!(!cron_matches_local("0 1 1 1 *", &jan1_start).unwrap());
        assert!(!cron_matches_local("0 0 2 1 *", &jan1_start).unwrap());
        assert!(!cron_matches_local("0 0 1 2 *", &jan1_start).unwrap());

        let dec31_end = Local.with_ymd_and_hms(2026, 12, 31, 23, 59, 0).unwrap();
        assert!(cron_matches_local("59 23 31 12 4", &dec31_end).unwrap());
        assert!(!cron_matches_local("59 23 31 12 5", &dec31_end).unwrap());

        // Leap year Feb 29 (2024-02-29 is Thursday, dow=4) vs non-leap adjacent days.
        let leap_day = Local.with_ymd_and_hms(2024, 2, 29, 12, 30, 0).unwrap();
        assert!(cron_matches_local("30 12 29 2 4", &leap_day).unwrap());
        assert!(cron_matches_local("30 12 29 2 *", &leap_day).unwrap());

        let non_leap_feb28 = Local.with_ymd_and_hms(2025, 2, 28, 12, 30, 0).unwrap();
        let non_leap_mar1 = Local.with_ymd_and_hms(2025, 3, 1, 12, 30, 0).unwrap();
        assert!(!cron_matches_local("30 12 29 2 *", &non_leap_feb28).unwrap());
        assert!(!cron_matches_local("30 12 29 2 *", &non_leap_mar1).unwrap());

        // Typical DST spring-forward and fall-back dates match local wall-clock components.
        let spring_dt = Local.with_ymd_and_hms(2026, 3, 8, 3, 15, 0).unwrap();
        assert!(cron_matches_local("15 3 8 3 0", &spring_dt).unwrap());
        let fall_dt = Local
            .with_ymd_and_hms(2026, 11, 1, 1, 45, 0)
            .earliest()
            .unwrap();
        assert!(cron_matches_local("45 1 1 11 0", &fall_dt).unwrap());
    }

    #[test]
    fn test_cron_min_max_bounds_stepped_ranges_and_overlapping_lists() {
        // Minimum and maximum allowed values across all 5 fields.
        assert!(validate_cron_expr("0 0 1 1 0").is_ok());
        assert!(validate_cron_expr("59 23 31 12 6").is_ok());
        assert!(validate_cron_expr("59 23 31 12 7").is_ok());

        // Stepped ranges, overlapping lists, and non-zero minimum ranges.
        assert_eq!(
            parse_cron_field("10-20/3", 0, 59, false).unwrap(),
            vec![10, 13, 16, 19]
        );
        assert_eq!(
            parse_cron_field("5,1-3,2-4,5", 0, 59, false).unwrap(),
            vec![1, 2, 3, 4, 5]
        );
        assert_eq!(parse_cron_field("*/1", 1, 3, false).unwrap(), vec![1, 2, 3]);

        // Missing range endpoints and malformed wildcard tokens.
        assert!(validate_cron_expr("-5 * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 范围起始值无效"));
        assert!(validate_cron_expr("5- * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 范围结束值无效"));
        assert!(validate_cron_expr("*2 * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 数值格式无效"));
    }

    #[test]
    fn test_cron_month_end_transitions_and_stepped_range_matching() {
        // Month boundary: Jan 31 23:59 -> Feb 1 00:00.
        let jan_end = Local.with_ymd_and_hms(2026, 1, 31, 23, 59, 0).unwrap();
        let feb_start = Local.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap();
        assert!(cron_matches_local("59 23 31 1 *", &jan_end).unwrap());
        assert!(!cron_matches_local("59 23 31 1 *", &feb_start).unwrap());
        assert!(cron_matches_local("0 0 1 2 *", &feb_start).unwrap());

        // 30-day month boundary: Apr 30 with stepped range matching.
        let apr_30 = Local.with_ymd_and_hms(2026, 4, 30, 14, 45, 0).unwrap();
        assert!(cron_matches_local("15/15 8-18/2 30 4 4", &apr_30).unwrap());
        assert!(!cron_matches_local("15/15 8-18/2 31 4 *", &apr_30).unwrap());
    }

    #[test]
    fn test_cron_invalid_steps_overflow_and_degenerate_ranges() {
        let dt = Local.with_ymd_and_hms(2026, 6, 15, 10, 30, 0).unwrap();

        // Missing range before step delimiter and u32 overflow inputs.
        assert!(validate_cron_expr("/5 * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 数值格式无效"));
        assert!(validate_cron_expr("*/4294967296 * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 步长格式无效"));
        assert!(validate_cron_expr("4294967296 * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 数值格式无效"));
        assert!(validate_cron_expr("0-4294967296 * * * *")
            .unwrap_err()
            .to_string()
            .contains("Cron 范围结束值无效"));

        // Invalid ranges/steps propagate errors through cron_matches_local as well.
        assert!(cron_matches_local("*/0 * * * *", &dt).is_err());
        assert!(cron_matches_local("10-5 * * * *", &dt).is_err());
        assert!(cron_matches_local("1,,2 * * * *", &dt).is_err());

        // Degenerate single-point ranges, steps wider than the range, and non-zero minimums.
        assert_eq!(parse_cron_field("5-5", 0, 59, false).unwrap(), vec![5]);
        assert_eq!(parse_cron_field("5-5/3", 0, 59, false).unwrap(), vec![5]);
        assert_eq!(
            parse_cron_field("10-20/100", 0, 59, false).unwrap(),
            vec![10]
        );
        assert_eq!(parse_cron_field("59/10", 0, 59, false).unwrap(), vec![59]);
        assert_eq!(
            parse_cron_field("1/15", 1, 31, false).unwrap(),
            vec![1, 16, 31]
        );
        assert_eq!(
            parse_cron_field("1/3", 1, 12, false).unwrap(),
            vec![1, 4, 7, 10]
        );
        assert_eq!(parse_cron_field("7-0", 0, 6, true).unwrap(), vec![0]);
        assert_eq!(parse_cron_field("6-7", 0, 6, true).unwrap(), vec![6]);
    }

    #[test]
    fn test_cron_century_leap_years_and_boundary_wraparound() {
        // Century leap year 2000 (divisible by 400) vs next leap year 2028.
        let leap_2000 = Local.with_ymd_and_hms(2000, 2, 29, 0, 0, 0).unwrap();
        assert!(cron_matches_local("0 0 29 2 2", &leap_2000).unwrap());
        let leap_2028 = Local.with_ymd_and_hms(2028, 2, 29, 23, 59, 0).unwrap();
        assert!(cron_matches_local("59 23 29 2 2", &leap_2028).unwrap());

        // Non-leap century year 2100 (divisible by 100 but not 400) skips Feb 29.
        let feb28_2100 = Local.with_ymd_and_hms(2100, 2, 28, 23, 59, 0).unwrap();
        let mar1_2100 = Local.with_ymd_and_hms(2100, 3, 1, 0, 0, 0).unwrap();
        assert!(!cron_matches_local("59 23 29 2 *", &feb28_2100).unwrap());
        assert!(!cron_matches_local("0 0 29 2 *", &mar1_2100).unwrap());
        assert!(cron_matches_local("59 23 28 2 *", &feb28_2100).unwrap());
        assert!(cron_matches_local("0 0 1 3 *", &mar1_2100).unwrap());

        // Leap year Feb 28 -> Feb 29 -> Mar 1 wraparound.
        let feb28_2024 = Local.with_ymd_and_hms(2024, 2, 28, 23, 59, 0).unwrap();
        let feb29_2024 = Local.with_ymd_and_hms(2024, 2, 29, 0, 0, 0).unwrap();
        let mar1_2024 = Local.with_ymd_and_hms(2024, 3, 1, 0, 0, 0).unwrap();
        assert!(cron_matches_local("59 23 28 2 3", &feb28_2024).unwrap());
        assert!(cron_matches_local("0 0 29 2 4", &feb29_2024).unwrap());
        assert!(cron_matches_local("0 0 1 3 5", &mar1_2024).unwrap());

        // Year-end to year-start wraparound: 2025-12-31 23:59 -> 2026-01-01 00:00.
        let year_end = Local.with_ymd_and_hms(2025, 12, 31, 23, 59, 0).unwrap();
        let year_start = Local.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        assert!(cron_matches_local("59 23 31 12 3", &year_end).unwrap());
        assert!(!cron_matches_local("59 23 31 12 *", &year_start).unwrap());
        assert!(cron_matches_local("0 0 1 1 4", &year_start).unwrap());

        // Day-of-week wraparound: Sat 23:59 (6) -> Sun 00:00 (0 / 7) -> Mon 00:00 (1).
        let sat_end = Local.with_ymd_and_hms(2026, 12, 5, 23, 59, 0).unwrap();
        let sun_start = Local.with_ymd_and_hms(2026, 12, 6, 0, 0, 0).unwrap();
        let mon_start = Local.with_ymd_and_hms(2026, 12, 7, 0, 0, 0).unwrap();
        assert!(cron_matches_local("59 23 * * 6", &sat_end).unwrap());
        assert!(cron_matches_local("0 0 * * 0", &sun_start).unwrap());
        assert!(cron_matches_local("0 0 * * 7", &sun_start).unwrap());
        assert!(!cron_matches_local("0 0 * * 6", &sun_start).unwrap());
        assert!(cron_matches_local("0 0 * * 1", &mon_start).unwrap());

        // Seconds component does not affect 5-field minute-resolution cron matching.
        let sec_zero = Local.with_ymd_and_hms(2026, 6, 15, 3, 0, 0).unwrap();
        let sec_last = Local.with_ymd_and_hms(2026, 6, 15, 3, 0, 59).unwrap();
        assert!(cron_matches_local("0 3 * * *", &sec_zero).unwrap());
        assert!(cron_matches_local("0 3 * * *", &sec_last).unwrap());
    }

    #[test]
    fn test_cron_dos_bounds_and_strict_ascii_digits() {
        // Leading '+' signs accepted by u32::from_str must be rejected.
        for plus_expr in [
            "+5 * * * *",
            "*/+2 * * * *",
            "+1-5 * * * *",
            "1-+5 * * * *",
            "1-5/+2 * * * *",
        ] {
            assert!(
                validate_cron_expr(plus_expr).is_err(),
                "expected leading '+' expression {plus_expr:?} to be rejected"
            );
        }

        // All 60 minutes listed explicitly fits within both length and part bounds.
        let all_minutes = (0..60).map(|m| m.to_string()).collect::<Vec<_>>().join(",");
        let full_min_expr = format!("{all_minutes} * * * *");
        assert!(full_min_expr.len() <= MAX_CRON_EXPR_LEN);
        assert!(validate_cron_expr(&full_min_expr).is_ok());

        // Exceeding MAX_CRON_FIELD_PARTS is rejected.
        let too_many_parts = vec!["0"; MAX_CRON_FIELD_PARTS + 1].join(",");
        let err = validate_cron_expr(&format!("{too_many_parts} * * * *"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("项数超过上限"), "unexpected error: {err}");

        // Exceeding MAX_CRON_EXPR_LEN is rejected before splitting.
        let padded = format!("{}0 3 * * *", " ".repeat(MAX_CRON_EXPR_LEN));
        let len_err = validate_cron_expr(&padded).unwrap_err().to_string();
        assert!(
            len_err.contains("长度超过上限"),
            "unexpected error: {len_err}"
        );
    }
}
