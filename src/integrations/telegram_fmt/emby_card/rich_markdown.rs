use super::super::escaping::escape_rich_markdown_inline;
use super::context::format_emby_overview;
use crate::integrations::notifications::{
    build_emby_header_parts, format_emby_rating, EmbyMediaNotifyCard,
};
use crate::models::TelegramChannelConfig;
use chrono::Local;

pub(crate) fn render_emby_telegram_rich_markdown(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
) -> String {
    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let ts = if card.timestamp.trim().is_empty() {
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let rating_str = card.rating.and_then(format_emby_rating).unwrap_or_default();
    let overview = format_emby_overview(card);

    let mut lines: Vec<String> = Vec::new();
    if include_inline_poster {
        lines.push("![海报](tg://photo?id=poster)".to_string());
        lines.push(String::new());
    }
    match tg.template_preset.trim() {
        "minimal" => {
            let mut row = format!("**{} {}**", icon, header_name);
            if !card.library_name.trim().is_empty() {
                row.push_str(&format!(" · 📂 {}", card.library_name.trim()));
            }
            if !rating_str.is_empty() {
                row.push_str(&format!(" · ⭐ {}", rating_str));
            }
            lines.push(row);
        }
        "detailed" => {
            lines.push(format!("**{} {} · 新入库**", icon, header_name));
            lines.push(String::new());
            lines.push("| 类型 | 媒体库 | 评分 |".to_string());
            lines.push("| --- | --- | --- |".to_string());
            let lib = if card.library_name.trim().is_empty() {
                "-".to_string()
            } else {
                escape_rich_markdown_inline(card.library_name.trim())
            };
            let rate = if rating_str.is_empty() {
                "-".to_string()
            } else {
                format!("⭐ {}", rating_str)
            };
            lines.push(format!("| {} | {} | {} |", kind_cn, lib, rate));
            if !card.tmdb_id.trim().is_empty() || !card.imdb_id.trim().is_empty() {
                let mut ids = Vec::new();
                if !card.tmdb_id.trim().is_empty() {
                    ids.push(format!("🎬 TMDB `{}`", card.tmdb_id.trim()));
                }
                if !card.imdb_id.trim().is_empty() {
                    ids.push(format!("🎞️ IMDb `{}`", card.imdb_id.trim()));
                }
                lines.push(String::new());
                lines.push(ids.join(" · "));
            }
            if !overview.is_empty() {
                lines.push(String::new());
                lines.push(format!("📝 {}", overview));
            }
            lines.push(String::new());
            lines.push("---".to_string());
            lines.push(format!("*🕒 {} · Emby*", ts));
        }
        _ => {
            lines.push(format!("**{} {} · 新入库**", icon, header_name));
            let mut meta = Vec::new();
            if !rating_str.is_empty() {
                meta.push(format!("⭐ {}", rating_str));
            }
            meta.push(kind_cn.to_string());
            if !card.library_name.trim().is_empty() {
                meta.push(format!("📂 {}", card.library_name.trim()));
            }
            if !card.tmdb_id.trim().is_empty() {
                meta.push(format!("TMDB `{}`", card.tmdb_id.trim()));
            }
            lines.push(meta.join(" · "));
            if !overview.is_empty() {
                lines.push(String::new());
                lines.push(format!("📝 {}", overview));
            }
            lines.push(String::new());
            lines.push(format!("*🕒 {}*", ts));
        }
    }
    lines.join("\n")
}
