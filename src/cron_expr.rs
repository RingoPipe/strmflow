use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Datelike, Local, Timelike};
use std::collections::HashSet;

fn parse_cron_step(part: &str) -> Result<(&str, u32)> {
    let Some((l, r)) = part.split_once('/') else {
        return Ok((part, 1u32));
    };
    let st: u32 = r
        .trim()
        .parse()
        .map_err(|_| anyhow!("Cron 步长格式无效：'{}'", part))?;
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
        let raw_a: u32 = a_s
            .trim()
            .parse()
            .map_err(|_| anyhow!("Cron 范围起始值无效：'{}'", part))?;
        let raw_b: u32 = b_s
            .trim()
            .parse()
            .map_err(|_| anyhow!("Cron 范围结束值无效：'{}'", part))?;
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
    let raw_v: u32 = range_s
        .parse()
        .map_err(|_| anyhow!("Cron 数值格式无效：'{}'", part))?;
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

fn parse_cron_field(expr: &str, min_val: u32, max_val: u32, is_dow: bool) -> Result<Vec<u32>> {
    let mut vals: HashSet<u32> = HashSet::new();
    for raw_part in expr.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            bail!("Cron 字段存在空项：'{}'", expr);
        }
        let (range_s, step) = parse_cron_step(part)?;
        let (start, end) = parse_cron_range(range_s, step, min_val, max_val, is_dow, part)?;

        let mut cur = start;
        while cur <= end {
            vals.insert(cur);
            match cur.checked_add(step) {
                Some(next) if next <= end => cur = next,
                _ => break,
            }
        }
    }
    let mut out: Vec<u32> = vals.into_iter().collect();
    out.sort_unstable();
    Ok(out)
}

fn parse_cron_fields(expr: &str) -> Result<[Vec<u32>; 5]> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        bail!("Cron 表达式必须是 5 段（分 时 日 月 周），例如 '0 3 * * *'");
    }
    Ok([
        parse_cron_field(parts[0], 0, 59, false)?,
        parse_cron_field(parts[1], 0, 23, false)?,
        parse_cron_field(parts[2], 1, 31, false)?,
        parse_cron_field(parts[3], 1, 12, false)?,
        parse_cron_field(parts[4], 0, 6, true)?,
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

    Ok(mins.contains(&m)
        && hours.contains(&h)
        && doms.contains(&dom)
        && months.contains(&mon)
        && dows.contains(&dow))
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
    fn test_cron_field_boundaries_and_ranges_steps_lists() {
        // Minimum and maximum allowed values across all 5 fields.
        assert!(validate_cron_expr("0 0 1 1 0").is_ok());
        assert!(validate_cron_expr("59 23 31 12 6").is_ok());
        assert!(validate_cron_expr("59 23 31 12 7").is_ok());

        // Step expressions, ranges, lists, overlapping ranges, and large steps.
        assert_eq!(
            parse_cron_field("*/15", 0, 59, false).unwrap(),
            vec![0, 15, 30, 45]
        );
        assert_eq!(parse_cron_field("*/100", 0, 59, false).unwrap(), vec![0]);
        assert_eq!(
            parse_cron_field("5/20", 0, 59, false).unwrap(),
            vec![5, 25, 45]
        );
        assert_eq!(
            parse_cron_field("10-20/3", 0, 59, false).unwrap(),
            vec![10, 13, 16, 19]
        );
        assert_eq!(
            parse_cron_field("5,1-3,2-4,5", 0, 59, false).unwrap(),
            vec![1, 2, 3, 4, 5]
        );
        assert_eq!(parse_cron_field("*/1", 1, 3, false).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_cron_field("7", 0, 6, true).unwrap(), vec![0]);
        assert_eq!(
            parse_cron_field("1-7", 0, 6, true).unwrap(),
            vec![1, 2, 3, 4, 5, 6]
        );
        assert_eq!(
            parse_cron_field("0-7", 0, 6, true).unwrap(),
            vec![0, 1, 2, 3, 4, 5, 6]
        );
        assert_eq!(
            parse_cron_field("7/2", 0, 6, true).unwrap(),
            vec![0, 2, 4, 6]
        );

        // Extra whitespace between fields is accepted by split_whitespace.
        assert!(validate_cron_expr("  0\t3   *  *  1,3,5  ").is_ok());
    }

    #[test]
    fn test_cron_invalid_syntax_and_out_of_bounds_errors() {
        let wrong_field_counts = ["", "   ", "* * * *", "* * * * * *"];
        for expr in wrong_field_counts {
            let err = validate_cron_expr(expr).unwrap_err().to_string();
            assert!(
                err.contains("必须是 5 段"),
                "expected 5-segment error for {:?}, got {}",
                expr,
                err
            );
        }

        let invalid_cases = [
            ("60 * * * *", "Cron 数值超出允许区间"),
            ("* 24 * * *", "Cron 数值超出允许区间"),
            ("* * 0 * *", "Cron 数值超出允许区间"),
            ("* * 32 * *", "Cron 数值超出允许区间"),
            ("* * * 0 *", "Cron 数值超出允许区间"),
            ("* * * 13 *", "Cron 数值超出允许区间"),
            ("* * * * 8", "Cron 数值超出允许区间"),
            ("10-5 * * * *", "Cron 范围超出允许区间"),
            ("* * 0-5 * *", "Cron 范围超出允许区间"),
            ("* * * 1-13 *", "Cron 范围超出允许区间"),
            ("* * * * 0-8", "Cron 范围超出允许区间"),
            ("*/0 * * * *", "Cron 步长不能为 0"),
            ("1-10/0 * * * *", "Cron 步长不能为 0"),
            ("*/abc * * * *", "Cron 步长格式无效"),
            ("*/-1 * * * *", "Cron 步长格式无效"),
            ("*/ * * * *", "Cron 步长格式无效"),
            ("1/2/3 * * * *", "Cron 步长格式无效"),
            ("a-5 * * * *", "Cron 范围起始值无效"),
            ("1-b * * * *", "Cron 范围结束值无效"),
            ("1-2-3 * * * *", "Cron 范围结束值无效"),
            ("-5 * * * *", "Cron 范围起始值无效"),
            ("5- * * * *", "Cron 范围结束值无效"),
            ("abc * * * *", "Cron 数值格式无效"),
            ("*2 * * * *", "Cron 数值格式无效"),
            (",0 * * * *", "Cron 字段存在空项"),
            ("0, * * * *", "Cron 字段存在空项"),
            ("0,,5 * * * *", "Cron 字段存在空项"),
        ];
        for (expr, expected_substr) in invalid_cases {
            let err = validate_cron_expr(expr)
                .expect_err(&format!("expected {:?} to fail", expr))
                .to_string();
            assert!(
                err.contains(expected_substr),
                "expected {:?} error to contain {:?}, got {:?}",
                expr,
                expected_substr,
                err
            );
        }

        let dt = Local.with_ymd_and_hms(2026, 6, 15, 12, 0, 0).unwrap();
        assert!(cron_matches_local("* * *", &dt).is_err());
        assert!(cron_matches_local("99 * * * *", &dt).is_err());
    }

    #[test]
    fn test_cron_calendar_boundaries_leap_years_and_wrap_around() {
        // Month boundary: Jan 31 23:59 -> Feb 1 00:00.
        let jan_end = Local.with_ymd_and_hms(2026, 1, 31, 23, 59, 0).unwrap();
        let feb_start = Local.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap();
        assert!(cron_matches_local("59 23 31 1 *", &jan_end).unwrap());
        assert!(!cron_matches_local("59 23 31 1 *", &feb_start).unwrap());
        assert!(cron_matches_local("0 0 1 2 *", &feb_start).unwrap());

        // Year wrap-around: Dec 31 23:59 -> Jan 1 00:00.
        let year_end = Local.with_ymd_and_hms(2026, 12, 31, 23, 59, 0).unwrap();
        let year_start = Local.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();
        assert!(cron_matches_local("59 23 31 12 *", &year_end).unwrap());
        assert!(!cron_matches_local("0 0 1 1 *", &year_end).unwrap());
        assert!(cron_matches_local("0 0 1 1 *", &year_start).unwrap());

        // Leap day: 2024-02-29 (Thursday, dow = 4) vs non-leap 2025-02-28 and 2025-03-01.
        let leap_day = Local.with_ymd_and_hms(2024, 2, 29, 0, 0, 0).unwrap();
        let non_leap_feb_28 = Local.with_ymd_and_hms(2025, 2, 28, 0, 0, 0).unwrap();
        let non_leap_mar_1 = Local.with_ymd_and_hms(2025, 3, 1, 0, 0, 0).unwrap();
        assert!(cron_matches_local("0 0 29 2 *", &leap_day).unwrap());
        assert!(cron_matches_local("0 0 29 2 4", &leap_day).unwrap());
        assert!(!cron_matches_local("0 0 29 2 5", &leap_day).unwrap());
        assert!(!cron_matches_local("0 0 29 2 *", &non_leap_feb_28).unwrap());
        assert!(!cron_matches_local("0 0 29 2 *", &non_leap_mar_1).unwrap());

        // 30-day month boundary: Apr 30 -> May 1, and stepped list matching.
        let apr_30 = Local.with_ymd_and_hms(2026, 4, 30, 14, 45, 0).unwrap();
        assert!(cron_matches_local("15/15 8-18/2 30 4 4", &apr_30).unwrap());
        assert!(!cron_matches_local("15/15 8-18/2 31 4 *", &apr_30).unwrap());
    }
}
