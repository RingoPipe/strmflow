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

fn normalize_dow(val: u32, is_dow: bool, is_range_end: bool) -> u32 {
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
            cur = cur.saturating_add(step);
            if cur > end || cur < start {
                break;
            }
        }
    }
    let mut out: Vec<u32> = vals.into_iter().collect();
    out.sort_unstable();
    Ok(out)
}

pub fn validate_cron_expr(expr: &str) -> Result<()> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        bail!("Cron 表达式必须是 5 段（分 时 日 月 周），例如 '0 3 * * *'");
    }
    parse_cron_field(parts[0], 0, 59, false)?;
    parse_cron_field(parts[1], 0, 23, false)?;
    parse_cron_field(parts[2], 1, 31, false)?;
    parse_cron_field(parts[3], 1, 12, false)?;
    parse_cron_field(parts[4], 0, 6, true)?;
    Ok(())
}

pub fn cron_matches_local(expr: &str, dt: &DateTime<Local>) -> Result<bool> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        bail!("Cron 表达式必须是 5 段（分 时 日 月 周），例如 '0 3 * * *'");
    }
    let mins = parse_cron_field(parts[0], 0, 59, false)?;
    let hours = parse_cron_field(parts[1], 0, 23, false)?;
    let doms = parse_cron_field(parts[2], 1, 31, false)?;
    let months = parse_cron_field(parts[3], 1, 12, false)?;
    let dows = parse_cron_field(parts[4], 0, 6, true)?;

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
}
