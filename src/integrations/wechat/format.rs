use crate::integrations::notifications::{
    build_emby_header_parts, format_emby_rating, truncate_chars_with_ellipsis, EmbyMediaNotifyCard,
};
use crate::integrations::telegram_fmt::{
    format_compact_stats, format_duration_compact, format_sync_folder_label,
    friendly_sync_mode_label,
};
use crate::models::{DownstreamChangeEvent, SyncExecutionStats, WeChatChannelConfig};
use chrono::Local;
use std::collections::BTreeMap;
use std::path::Path;

use super::body::WeChatPayload;

fn wechat_mode_kind(wc: &WeChatChannelConfig) -> &str {
    match wc.msg_type.trim().to_ascii_lowercase().as_str() {
        "text" => "text",
        "markdown" => "markdown",
        "news" => "news",
        _ => "auto",
    }
}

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

#[cfg(test)]
pub(in crate::integrations) fn build_wechat_emby_payload(
    wc: &WeChatChannelConfig,
    card: &EmbyMediaNotifyCard,
    plain_fallback: &str,
) -> WeChatPayload {
    build_wechat_emby_payload_with_mp(wc, card, plain_fallback, None)
}

pub(in crate::integrations) fn build_wechat_emby_payload_with_mp(
    wc: &WeChatChannelConfig,
    card: &EmbyMediaNotifyCard,
    plain_fallback: &str,
    mp: Option<&crate::models::MoviePilotConfig>,
) -> WeChatPayload {
    let kind = wechat_mode_kind(wc);
    if kind == "text" {
        return WeChatPayload::Text(plain_fallback.to_string());
    }
    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let rating = card.rating.and_then(format_emby_rating).unwrap_or_default();
    let ts = if card.timestamp.trim().is_empty() {
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let (link, link_label) = {
        let pub_link = card.public_link.trim().trim_end_matches('/');
        if pub_link.starts_with("http://") || pub_link.starts_with("https://") {
            let target_id = if !card.item_id.trim().is_empty() {
                card.item_id.trim()
            } else {
                card.series_id.trim()
            };
            let u = if !target_id.is_empty() && !pub_link.contains("#!/item") {
                format!("{}/web/index.html#!/item?id={}", pub_link, target_id)
            } else {
                pub_link.to_string()
            };
            (u, "▶️ 在 Emby 中查看")
        } else if !card.tmdb_id.trim().is_empty() {
            let k = if card.media_kind == "movie" {
                "movie"
            } else {
                "tv"
            };
            (
                format!("https://www.themoviedb.org/{}/{}", k, card.tmdb_id.trim()),
                "🎬 查看 TMDB 详情",
            )
        } else {
            (wc.default_link_url.trim().to_string(), "🔗 查看详情")
        }
    };

    let mut specs = crate::models::ParsedMediaSpecs {
        resolution: card.resolution.trim().to_string(),
        source: card.media_source.trim().to_string(),
        video_codec: card.video_codec.trim().to_string(),
        hdr_range: card.hdr_range.trim().to_string(),
        bit_depth: card.bit_depth.trim().to_string(),
        audio_codec: card.audio_codec.trim().to_string(),
        release_group: card.release_group.trim().to_string(),
        language: card.language.trim().to_string(),
    };
    if !card.suppress_path_spec_fallback && !card.item_path.trim().is_empty() {
        let parsed = match mp {
            Some(cfg) => {
                crate::models::parse_media_specs_with_templates(
                    &card.item_path,
                    &card.media_kind,
                    &cfg.movie_rename_format,
                    &cfg.tv_rename_format,
                )
                .specs
            }
            None => crate::models::parse_media_specs(&card.item_path),
        };
        specs.merge_fallback(parsed);
    }
    let quality_line = specs.quality_label();
    let spec_badge = match (quality_line.is_empty(), specs.release_group.is_empty()) {
        (false, false) => format!("{} · {}", quality_line, specs.release_group),
        (false, true) => quality_line.clone(),
        (true, false) => specs.release_group.clone(),
        (true, true) => String::new(),
    };

    if kind == "news"
        || (kind == "auto" && (!link.is_empty() || !wc.default_pic_url.trim().is_empty()))
    {
        let mut desc_parts: Vec<String> = Vec::new();
        let mut meta = Vec::new();
        if !card.library_name.trim().is_empty() {
            meta.push(format!("媒体库：{}", card.library_name.trim()));
        }
        meta.push(format!("类型：{}", kind_cn));
        if !rating.is_empty() {
            meta.push(format!("评分：{}", rating));
        }
        desc_parts.push(meta.join(" · "));
        if !spec_badge.is_empty() {
            desc_parts.push(format!("质量：{}", spec_badge));
        }
        if !card.overview.trim().is_empty() {
            desc_parts.push(truncate_chars_with_ellipsis(card.overview.trim(), 140));
        }
        return WeChatPayload::News {
            title: format!("{} {} · 新入库", icon, header_name),
            description: desc_parts.join("\n"),
            url: link,
            picurl: wc.default_pic_url.trim().to_string(),
        };
    }

    let mut lines = vec![format!("### {} {} · 新入库", icon, header_name)];
    if !card.library_name.trim().is_empty() {
        lines.push(format!(
            "> 📂 媒体库：**{}** · {}",
            card.library_name.trim(),
            kind_cn
        ));
    } else {
        lines.push(format!("> 📂 分类：**{}**", kind_cn));
    }
    if !rating.is_empty() {
        lines.push(format!("> ⭐ 评分：<font color=\"info\">{}</font>", rating));
    }
    if !quality_line.is_empty() {
        lines.push(format!("> 💎 质量：`{}`", quality_line));
    }
    if !specs.release_group.is_empty() {
        lines.push(format!("> 🏷️ 制作组：**{}**", specs.release_group));
    }
    if !specs.language.is_empty() {
        lines.push(format!("> 🌐 语言：{}", specs.language));
    }
    if !card.tmdb_id.trim().is_empty() {
        lines.push(format!("> 🔗 TMDB：`{}`", card.tmdb_id.trim()));
    }
    if !card.overview.trim().is_empty() {
        lines.push(String::new());
        lines.push(truncate_chars_with_ellipsis(card.overview.trim(), 180));
    }
    if !link.is_empty() {
        lines.push(String::new());
        lines.push(format!("[{}]({})", link_label, link));
    }
    lines.push(format!("<font color=\"comment\">🕒 {} · Emby</font>", ts));
    WeChatPayload::Markdown(lines.join("\n"))
}

pub(in crate::integrations) fn build_wechat_generic_payload(
    wc: &WeChatChannelConfig,
    category: &str,
    title: &str,
    content: &str,
    plain_fallback: &str,
) -> WeChatPayload {
    let kind = wechat_mode_kind(wc);
    if kind == "text" {
        return WeChatPayload::Text(plain_fallback.to_string());
    }
    let icon = if category == "circuit_breaker" {
        "🚨"
    } else {
        "🔔"
    };
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    if kind == "news" {
        return WeChatPayload::News {
            title: format!("{} {}", icon, title.trim()),
            description: content.trim().to_string(),
            url: wc.default_link_url.trim().to_string(),
            picurl: wc.default_pic_url.trim().to_string(),
        };
    }
    let color = if category == "circuit_breaker" {
        "warning"
    } else {
        "info"
    };
    let quoted = content
        .trim()
        .lines()
        .map(|l| format!("> {}", l.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    let md = format!(
        "### {} <font color=\"{}\">{}</font>\n{}\n\n<font color=\"comment\">🕒 {} · StrmFlow</font>",
        icon,
        color,
        title.trim(),
        quoted,
        ts
    );
    WeChatPayload::Markdown(md)
}
