use super::super::escaping::escape_telegram_html;

fn decorate_alert_key(k: &str) -> String {
    let (icon, normalized_label) = match k.trim() {
        "任务" => ("📌", "触发任务"),
        "阈值" => ("🛡️", "熔断阈值"),
        "状态" => ("🔒", "处置状态"),
        "原因" => ("⚠️", "异常原因"),
        "模式" => ("⚙️", "运行模式"),
        other => {
            let ic = if other.contains("任务") {
                "📌"
            } else if other.contains("阈值") || other.contains("上限") || other.contains("待删")
            {
                "🛡️"
            } else if other.contains("状态") {
                "🔒"
            } else if other.contains("模式") {
                "⚙️"
            } else if other.contains("原因") || other.contains("错误") || other.contains("异常")
            {
                "⚠️"
            } else {
                "📋"
            };
            (ic, other)
        }
    };
    if normalized_label
        .chars()
        .next()
        .is_some_and(|c| c as u32 > 0x2000 && !c.is_alphanumeric())
    {
        escape_telegram_html(&normalized_label.replace(' ', "\u{00A0}"))
    } else {
        format!("{}\u{00A0}{}", icon, escape_telegram_html(normalized_label))
    }
}

/// Parses structured alert content into a compact `<table bordered striped compact>`
/// plus an optional action-hint paragraph.
pub(super) fn build_alert_rich_table_html(
    content: &str,
) -> (String, String, String, String, String) {
    let mut kv_rows: Vec<(String, String)> = Vec::new();
    let mut free_lines: Vec<String> = Vec::new();
    let mut task_name = String::new();
    let mut threshold_summary = String::new();
    let mut status_text = String::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let split = line.split_once('：').or_else(|| line.split_once(": "));
        if let Some((k_raw, v_raw)) = split {
            let k = k_raw.trim();
            let v = v_raw.trim();
            if !k.is_empty() && !v.is_empty() && k.chars().count() <= 14 && !k.contains("http") {
                if k.contains("任务") && task_name.is_empty() {
                    task_name = v.to_string();
                } else if (k.contains("阈值") || k.contains("待删")) && threshold_summary.is_empty()
                {
                    threshold_summary = v.to_string();
                } else if k.contains("状态") && status_text.is_empty() {
                    status_text = v.to_string();
                }
                kv_rows.push((k.to_string(), v.to_string()));
                continue;
            }
        }
        free_lines.push(line.to_string());
    }

    let action_hint = free_lines.join("\n");
    if kv_rows.len() < 2 {
        let body = content
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(escape_telegram_html)
            .collect::<Vec<_>>()
            .join("<br>");
        return (
            format!("<p>{}</p>", body),
            task_name,
            threshold_summary,
            status_text,
            action_hint,
        );
    }

    let mut table = String::from("<table bordered striped compact>\n");
    for (k, v) in &kv_rows {
        let escaped_v = escape_telegram_html(v);
        if v.chars().count() <= 16 {
            table.push_str(&format!(
                "<tr><td>{}</td><td><b>{}</b></td></tr>\n",
                decorate_alert_key(k),
                escaped_v,
            ));
        } else {
            table.push_str(&format!(
                "<tr><td>{}</td><td>{}</td></tr>\n",
                decorate_alert_key(k),
                escaped_v,
            ));
        }
    }
    table.push_str("</table>");

    if !free_lines.is_empty() {
        let hint_html = free_lines
            .iter()
            .map(|l| escape_telegram_html(l))
            .collect::<Vec<_>>()
            .join("<br>");
        table.push_str(&format!("\n<hr/>\n<p><b>处理指引</b><br>{}</p>", hint_html));
    }

    (
        table,
        task_name,
        threshold_summary,
        status_text,
        action_hint,
    )
}
