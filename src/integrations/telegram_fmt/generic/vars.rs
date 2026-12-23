use super::super::escaping::format_tg_time_html;
use super::alert_table::build_alert_rich_table_html;
use chrono::Local;
use std::collections::{HashMap, HashSet};

pub(in super::super) fn build_generic_vars(
    title: &str,
    content: &str,
) -> (HashMap<&'static str, String>, i64) {
    let trimmed_title = title.trim();
    let trimmed_content = content.trim();
    let dedup_content = if !trimmed_title.is_empty() {
        trimmed_content
            .strip_prefix(trimmed_title)
            .map(str::trim_start)
            .unwrap_or(trimmed_content)
    } else {
        trimmed_content
    };
    let now = Local::now();
    let unix_ts = now.timestamp();
    let ts = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let timestamp_html = format_tg_time_html(unix_ts, &ts);
    let (alert_table_html, task_name, threshold_summary, status_text, action_hint) =
        build_alert_rich_table_html(dedup_content);
    let vars = HashMap::from([
        ("app_name", "StrmFlow".to_string()),
        ("title", trimmed_title.to_string()),
        ("content", dedup_content.to_string()),
        ("task_name", task_name),
        ("threshold_summary", threshold_summary),
        ("status_text", status_text),
        ("action_hint", action_hint),
        ("alert_table_html", alert_table_html),
        ("timestamp", ts),
        ("unix_time", unix_ts.to_string()),
        ("timestamp_html", timestamp_html.clone()),
        ("tg_time", timestamp_html),
    ]);
    (vars, unix_ts)
}

pub(super) fn generic_raw_html_vars() -> HashSet<&'static str> {
    HashSet::from(["timestamp_html", "tg_time", "alert_table_html"])
}
