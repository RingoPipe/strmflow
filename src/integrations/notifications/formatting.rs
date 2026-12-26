use crate::models::{DownstreamChangeEvent, SyncExecutionStats};
#[cfg(test)]
use chrono::Local;

use super::super::telegram_fmt::format_tree_summary_plain;

#[cfg(test)]
const TELEGRAM_CAPTION_MAX_CHARS: usize = 1024;
const TELEGRAM_OVERVIEW_MAX_CHARS: usize = 240;

#[derive(Debug, Clone, Default)]
pub struct EmbyMediaNotifyCard {
    pub media_kind: String, // "movie" | "episode" | "series" | "other"
    pub title: String,
    pub episode_label: String, // e.g. "S01 E09" or "S01 E05-E12"
    pub year: Option<u32>,
    pub rating: Option<f64>,
    pub library_name: String,
    pub tmdb_id: String,
    pub imdb_id: String,
    pub overview: String,
    pub item_path: String,
    pub public_link: String,
    pub timestamp: String,
    pub item_id: String,
    pub series_id: String,
    pub season_number: Option<u32>,
    pub episode_numbers: Vec<u32>,
    pub resolution: String,
    pub media_source: String,
    pub video_codec: String,
    pub hdr_range: String,
    pub bit_depth: String,
    pub audio_codec: String,
    pub release_group: String,
    pub language: String,
    pub suppress_path_spec_fallback: bool,
    pub poster_bytes: Option<Vec<u8>>,
    pub poster_content_type: Option<&'static str>,
}

#[cfg(test)]
pub(crate) fn escape_telegram_markdown(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '*' | '_' | '`' | '[' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn truncate_chars_with_ellipsis(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        return trimmed.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = trimmed.chars().take(keep).collect();
    format!("{}...", prefix.trim_end())
}

pub(crate) fn format_emby_rating(rating: f64) -> Option<String> {
    if !rating.is_finite() || rating <= 0.0 {
        return None;
    }
    let rounded = (rating * 10.0).round() / 10.0;
    if (rounded.fract()).abs() < 1e-6 {
        Some(format!("{:.0}/10", rounded))
    } else {
        Some(format!("{:.1}/10", rounded))
    }
}

pub(crate) fn build_emby_header_parts(
    card: &EmbyMediaNotifyCard,
) -> (&'static str, &'static str, String) {
    let title = if card.title.trim().is_empty() {
        "未知媒体"
    } else {
        card.title.trim()
    };
    match card.media_kind.as_str() {
        "movie" => {
            let label = match card.year {
                Some(y) if y > 0 => format!("{} ({})", title, y),
                _ => title.to_string(),
            };
            ("🎬", "电影", label)
        }
        "episode" | "series" => {
            let label = if card.episode_label.trim().is_empty() {
                title.to_string()
            } else {
                format!("{} {}", title, card.episode_label.trim())
            };
            ("📺", "剧集", label)
        }
        _ => ("📺", "媒体", title.to_string()),
    }
}

#[cfg(test)]
pub(crate) fn format_emby_telegram_markdown(card: &EmbyMediaNotifyCard) -> String {
    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let ts = if card.timestamp.trim().is_empty() {
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let mut lines = vec![format!(
        "*{} 新入库 {} {}*",
        icon,
        kind_cn,
        escape_telegram_markdown(&header_name)
    )];
    if let Some(score) = card.rating.and_then(format_emby_rating) {
        lines.push(format!("⭐ 评分：{}", score));
    }
    lines.push(format!("📚 类型：{}", kind_cn));
    if !card.library_name.trim().is_empty() {
        lines.push(format!(
            "📂 媒体库：{}",
            escape_telegram_markdown(card.library_name.trim())
        ));
    }
    if !card.tmdb_id.trim().is_empty() {
        lines.push(format!(
            "🎬 TMDB ID：{}",
            escape_telegram_markdown(card.tmdb_id.trim())
        ));
    }
    if !card.imdb_id.trim().is_empty() {
        lines.push(format!(
            "🎞️ IMDB ID：{}",
            escape_telegram_markdown(card.imdb_id.trim())
        ));
    }
    lines.push(format!("🕒 时间：{}", escape_telegram_markdown(&ts)));
    if !card.public_link.trim().is_empty() {
        lines.push(format!(
            "🔗 播放入口：{}",
            escape_telegram_markdown(card.public_link.trim())
        ));
    }

    let base = lines.join("\n");
    let overview_raw = card.overview.trim();
    if overview_raw.is_empty() {
        return truncate_chars_with_ellipsis(&base, TELEGRAM_CAPTION_MAX_CHARS);
    }
    let overview_prefix = "\n\n📝 剧情：";
    let base_chars = base.chars().count() + overview_prefix.chars().count();
    let remaining = TELEGRAM_CAPTION_MAX_CHARS.saturating_sub(base_chars);
    if remaining < 12 {
        return truncate_chars_with_ellipsis(&base, TELEGRAM_CAPTION_MAX_CHARS);
    }
    let budget = remaining.min(TELEGRAM_OVERVIEW_MAX_CHARS);
    let escaped_overview =
        escape_telegram_markdown(&truncate_chars_with_ellipsis(overview_raw, budget));
    let full = format!("{}{}{}", base, overview_prefix, escaped_overview);
    if full.chars().count() <= TELEGRAM_CAPTION_MAX_CHARS {
        full
    } else {
        let safe_raw = truncate_chars_with_ellipsis(overview_raw, budget / 2);
        format!(
            "{}{}{}",
            base,
            overview_prefix,
            escape_telegram_markdown(&safe_raw)
        )
    }
}

pub(crate) fn format_emby_plain_content(card: &EmbyMediaNotifyCard) -> String {
    let (_, kind_cn, header_name) = build_emby_header_parts(card);
    let mut lines = vec![format!("名称：{}", header_name)];
    if !card.item_path.trim().is_empty() {
        lines.push(format!("路径：{}", card.item_path.trim()));
    }
    lines.push(format!("类型：{}", kind_cn));
    if let Some(score) = card.rating.and_then(format_emby_rating) {
        lines.push(format!("评分：{}", score));
    }
    if !card.library_name.trim().is_empty() {
        lines.push(format!("媒体库：{}", card.library_name.trim()));
    }
    if !card.tmdb_id.trim().is_empty() {
        lines.push(format!("TMDB ID：{}", card.tmdb_id.trim()));
    }
    if !card.imdb_id.trim().is_empty() {
        lines.push(format!("IMDB ID：{}", card.imdb_id.trim()));
    }
    if !card.public_link.trim().is_empty() {
        lines.push(format!("播放入口：{}", card.public_link.trim()));
    }
    if !card.overview.trim().is_empty() {
        lines.push(format!(
            "剧情：{}",
            truncate_chars_with_ellipsis(card.overview.trim(), TELEGRAM_OVERVIEW_MAX_CHARS)
        ));
    }
    lines.join("\n")
}

/// Builds a clean grouped tree summary message for realtime/batch STRM updates.
pub(crate) fn format_tree_summary(
    title: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> String {
    format_tree_summary_plain(title, stats, events)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_chars_with_ellipsis_handles_exact_cjk_and_small_limits() {
        assert_eq!(truncate_chars_with_ellipsis("  hello  ", 5), "hello");
        assert_eq!(truncate_chars_with_ellipsis("你好世界和平", 5), "你好...");
        assert_eq!(truncate_chars_with_ellipsis("abcdef", 2), "...");
    }

    #[test]
    fn format_emby_rating_handles_non_finite_non_positive_and_rounding() {
        assert_eq!(format_emby_rating(f64::NAN), None);
        assert_eq!(format_emby_rating(f64::INFINITY), None);
        assert_eq!(format_emby_rating(0.0), None);
        assert_eq!(format_emby_rating(-3.5), None);
        assert_eq!(format_emby_rating(8.0), Some("8/10".to_string()));
        assert_eq!(format_emby_rating(8.96), Some("9/10".to_string()));
        assert_eq!(format_emby_rating(8.44), Some("8.4/10".to_string()));
    }

    #[test]
    fn build_emby_header_parts_and_plain_content_cover_media_kinds() {
        let empty = EmbyMediaNotifyCard::default();
        assert_eq!(
            build_emby_header_parts(&empty),
            ("📺", "媒体", "未知媒体".to_string())
        );

        let movie = EmbyMediaNotifyCard {
            media_kind: "movie".to_string(),
            title: "Inception".to_string(),
            year: Some(2010),
            rating: Some(8.8),
            library_name: "Movies".to_string(),
            tmdb_id: "27205".to_string(),
            imdb_id: "tt1375666".to_string(),
            item_path: "/media/Inception.strm".to_string(),
            public_link: "https://emby.example.com/item/1".to_string(),
            overview: "Dreams within dreams".to_string(),
            ..Default::default()
        };
        assert_eq!(
            build_emby_header_parts(&movie),
            ("🎬", "电影", "Inception (2010)".to_string())
        );
        let plain = format_emby_plain_content(&movie);
        assert!(plain.contains("名称：Inception (2010)"));
        assert!(plain.contains("评分：8.8/10"));
        assert!(plain.contains("IMDB ID：tt1375666"));
        assert!(plain.contains("剧情：Dreams within dreams"));

        let ep = EmbyMediaNotifyCard {
            media_kind: "episode".to_string(),
            title: "Severance".to_string(),
            episode_label: "S02 E01-E03".to_string(),
            ..Default::default()
        };
        assert_eq!(
            build_emby_header_parts(&ep),
            ("📺", "剧集", "Severance S02 E01-E03".to_string())
        );
    }
}
