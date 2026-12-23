use crate::integrations::telegram_fmt::{
    format_compact_stats, format_duration_compact, format_sync_folder_label,
    friendly_sync_mode_label,
};
use crate::models::{DownstreamChangeEvent, SyncExecutionStats, WeChatChannelConfig};
use chrono::Local;
use std::collections::BTreeMap;
use std::path::Path;

use super::super::body::WeChatPayload;
use super::wechat_mode_kind;

pub(in crate::integrations) fn build_wechat_sync_payload(
    wc: &WeChatChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
    plain_fallback: &str,
) -> WeChatPayload {
    let kind = wechat_mode_kind(wc);
    if kind == "text" {
        return WeChatPayload::Text(plain_fallback.to_string());
    }
    let is_realtime = category == "realtime_strm";
    let icon = if is_realtime { "⚡" } else { "📦" };
    let label = if is_realtime {
        "实时同步"
    } else {
        "同步完成"
    };
    let mode_cn = friendly_sync_mode_label(&stats.mode);
    let dur = format_duration_compact(stats.duration_ms);
    let stats_line = format_compact_stats(stats);
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    if kind == "news" {
        let desc = format!(
            "模式：{} · 耗时：{}\n统计：{}\n时间：{}",
            mode_cn, dur, stats_line, ts
        );
        return WeChatPayload::News {
            title: format!("{} {} · {}", icon, label, stats.task_name),
            description: desc,
            url: wc.default_link_url.trim().to_string(),
            picurl: wc.default_pic_url.trim().to_string(),
        };
    }

    let mut grouped: BTreeMap<String, Vec<(&'static str, String)>> = BTreeMap::new();
    for ev in events.iter().take(24) {
        let folder = format_sync_folder_label(&ev.local_path);
        let norm = ev.local_path.replace('\\', "/");
        let name = Path::new(&norm)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| ev.local_path.clone());
        let badge = match ev.action.as_str() {
            "create" => "+",
            "delete" => "-",
            _ => "~",
        };
        grouped.entry(folder).or_default().push((badge, name));
    }

    let mut lines = vec![
        format!("### {} {} · {}", icon, label, stats.task_name),
        format!(
            "> 模式：**{}** · 耗时：<font color=\"info\">{}</font>",
            mode_cn, dur
        ),
        format!("> 统计：<font color=\"info\">{}</font>", stats_line),
    ];
    if !grouped.is_empty() {
        lines.push(String::new());
        for (folder, items) in grouped.into_iter().take(6) {
            lines.push(format!("**📁 {}**", folder));
            for (badge, name) in items.into_iter().take(6) {
                let color = if badge == "-" { "warning" } else { "info" };
                lines.push(format!(
                    "> <font color=\"{}\">{}</font> `{}`",
                    color, badge, name
                ));
            }
        }
    }
    lines.push(String::new());
    lines.push(format!(
        "<font color=\"comment\">🕒 {} · StrmFlow</font>",
        ts
    ));
    WeChatPayload::Markdown(lines.join("\n"))
}
