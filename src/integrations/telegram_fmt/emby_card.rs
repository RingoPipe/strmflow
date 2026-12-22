use super::super::notifications::{
    build_emby_header_parts, format_emby_rating, truncate_chars_with_ellipsis, EmbyMediaNotifyCard,
};
use super::escaping::{
    escape_rich_markdown_inline, escape_telegram_html, escape_telegram_markdown_v2,
    escape_telegram_markdown_v2_code, format_tg_time_html, format_tg_time_markdown_v2,
};
use super::presets::{preset_template_for, rich_html_preset_template_for};
use super::sync_details::wrap_markdown_v2_blockquote;
use super::template::{html_to_telegram_markdown_v2, render_template_str};
use super::{MpNamingTemplates, TELEGRAM_OVERVIEW_MAX_CHARS};
use crate::models::{parse_media_specs_with_templates, ParsedMediaSpecs, TelegramChannelConfig};
use chrono::Local;
use std::collections::{HashMap, HashSet};

pub(super) fn resolve_emby_play_url(card: &EmbyMediaNotifyCard) -> String {
    let pub_link = card.public_link.trim().trim_end_matches('/');
    if !(pub_link.starts_with("http://") || pub_link.starts_with("https://")) {
        return String::new();
    }
    let target_id = if !card.item_id.trim().is_empty() {
        card.item_id.trim()
    } else {
        card.series_id.trim()
    };
    if !target_id.is_empty() && !pub_link.contains("#!/item") {
        format!("{}/web/index.html#!/item?id={}", pub_link, target_id)
    } else {
        pub_link.to_string()
    }
}

pub(super) fn resolve_emby_tmdb_url(card: &EmbyMediaNotifyCard) -> String {
    let tmdb = card.tmdb_id.trim();
    if !tmdb.is_empty() && tmdb.chars().all(|c| c.is_ascii_digit()) {
        let kind = if card.media_kind == "movie" {
            "movie"
        } else {
            "tv"
        };
        format!("https://www.themoviedb.org/{}/{}", kind, tmdb)
    } else {
        String::new()
    }
}

pub(super) fn resolve_emby_imdb_url(card: &EmbyMediaNotifyCard) -> String {
    let imdb = card.imdb_id.trim();
    if imdb.starts_with("tt") && imdb.len() > 2 && imdb[2..].chars().all(|c| c.is_ascii_digit()) {
        format!("https://www.imdb.com/title/{}/", imdb)
    } else {
        String::new()
    }
}

pub(super) fn build_emby_common_vars(
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
    mp: MpNamingTemplates<'_>,
) -> (HashMap<&'static str, String>, i64) {
    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let now = Local::now();
    let unix_ts = now.timestamp();
    let ts = if card.timestamp.trim().is_empty() {
        now.format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let timestamp_html = format_tg_time_html(unix_ts, &ts);
    let rating_str = card.rating.and_then(format_emby_rating).unwrap_or_default();
    let overview = if card.overview.trim().is_empty() {
        String::new()
    } else {
        truncate_chars_with_ellipsis(card.overview.trim(), TELEGRAM_OVERVIEW_MAX_CHARS)
    };
    let poster_html = if include_inline_poster {
        "<img src=\"tg://photo?id=poster\" alt=\"海报\"/>".to_string()
    } else {
        String::new()
    };
    let play_url = resolve_emby_play_url(card);
    let tmdb_url = resolve_emby_tmdb_url(card);
    let imdb_url = resolve_emby_imdb_url(card);
    let primary_href = if !play_url.is_empty() {
        &play_url
    } else if !tmdb_url.is_empty() {
        &tmdb_url
    } else {
        &imdb_url
    };
    let title_link_html = if !primary_href.is_empty() {
        format!(
            "<a href=\"{}\">{}</a>",
            escape_telegram_html(primary_href),
            escape_telegram_html(&header_name)
        )
    } else {
        escape_telegram_html(&header_name)
    };
    let lib = card.library_name.trim();
    let category_path = if lib.is_empty() {
        kind_cn.to_string()
    } else {
        format!("{} / {}", kind_cn, lib)
    };
    let has_ids = if !card.tmdb_id.trim().is_empty() || !card.imdb_id.trim().is_empty() {
        "1".to_string()
    } else {
        String::new()
    };
    let both_ids = if !card.tmdb_id.trim().is_empty() && !card.imdb_id.trim().is_empty() {
        "1".to_string()
    } else {
        String::new()
    };

    let mut specs = ParsedMediaSpecs {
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
        specs.merge_fallback(
            parse_media_specs_with_templates(&card.item_path, &card.media_kind, mp.movie, mp.tv)
                .specs,
        );
    }
    let format_spec_pills = |tokens: &[String]| -> String {
        tokens
            .iter()
            .map(|t| format!("<code>{}</code>", escape_telegram_html(t)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let raw_quality = specs.quality_label();
    let media_specs = specs.summary_line();
    let quality = if raw_quality.is_empty() {
        media_specs.clone()
    } else {
        raw_quality.clone()
    };
    let mut quality_pills: Vec<String> = Vec::new();
    if !raw_quality.is_empty() {
        quality_pills.push(raw_quality);
    }
    if !specs.video_codec.is_empty() {
        quality_pills.push(specs.video_codec.clone());
    }
    if !specs.hdr_range.is_empty() {
        quality_pills.push(specs.hdr_range.clone());
    } else if !specs.bit_depth.is_empty() {
        quality_pills.push(specs.bit_depth.clone());
    }
    if !specs.audio_codec.is_empty() {
        quality_pills.push(specs.audio_codec.clone());
    }
    let quality_html = format_spec_pills(&quality_pills);
    let video_specs = specs.video_summary_line();
    let video_specs_html = format_spec_pills(&specs.video_tokens());
    let media_specs_html = format_spec_pills(&specs.spec_tokens());
    let has_media_specs = if !media_specs.is_empty() || !specs.release_group.is_empty() {
        "1".to_string()
    } else {
        String::new()
    };

    let vars = HashMap::from([
        ("app_name", "StrmFlow".to_string()),
        ("icon", icon.to_string()),
        ("kind_cn", kind_cn.to_string()),
        ("category_path", category_path),
        ("header_name", header_name),
        ("title_link_html", title_link_html),
        ("title", card.title.trim().to_string()),
        ("episode_label", card.episode_label.trim().to_string()),
        ("season_episode", card.episode_label.trim().to_string()),
        (
            "year",
            card.year
                .filter(|&y| y > 0)
                .map(|y| y.to_string())
                .unwrap_or_default(),
        ),
        ("rating", rating_str),
        ("library_name", lib.to_string()),
        ("quality", quality),
        ("quality_html", quality_html),
        ("resolution", specs.resolution),
        ("media_source", specs.source),
        ("video_codec", specs.video_codec),
        ("hdr_range", specs.hdr_range),
        ("bit_depth", specs.bit_depth),
        ("audio_codec", specs.audio_codec),
        ("release_group", specs.release_group),
        ("language", specs.language),
        ("video_specs", video_specs),
        ("video_specs_html", video_specs_html),
        ("media_specs", media_specs),
        ("media_specs_html", media_specs_html),
        ("has_media_specs", has_media_specs),
        ("tmdb_id", card.tmdb_id.trim().to_string()),
        ("tmdb_url", tmdb_url),
        ("imdb_id", card.imdb_id.trim().to_string()),
        ("imdb_url", imdb_url),
        ("has_ids", has_ids),
        ("both_ids", both_ids),
        ("overview", overview),
        ("item_path", card.item_path.trim().to_string()),
        ("public_link", play_url.clone()),
        ("emby_url", play_url.clone()),
        ("play_url", play_url),
        ("timestamp", ts),
        ("unix_time", unix_ts.to_string()),
        ("timestamp_html", timestamp_html.clone()),
        ("tg_time", timestamp_html),
        ("poster_html", poster_html),
    ]);
    (vars, unix_ts)
}

fn emby_raw_html_vars() -> HashSet<&'static str> {
    HashSet::from([
        "timestamp_html",
        "tg_time",
        "poster_html",
        "title_link_html",
        "quality_html",
        "video_specs_html",
        "media_specs_html",
    ])
}

pub(crate) fn render_emby_telegram_html(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
) -> String {
    render_emby_telegram_html_with_mp(tg, card, MpNamingTemplates::default())
}

pub(crate) fn render_emby_telegram_html_with_mp(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    mp: MpNamingTemplates<'_>,
) -> String {
    let (vars, _) = build_emby_common_vars(card, false, mp);
    let raw_html_vars = emby_raw_html_vars();
    let custom = tg
        .custom_templates
        .get("emby_event")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let tpl = custom.unwrap_or_else(|| preset_template_for(&tg.template_preset, "emby_event"));
    render_template_str(tpl, &vars, &raw_html_vars)
}

pub(crate) fn render_emby_telegram_rich_html(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
) -> String {
    render_emby_telegram_rich_html_with_mp(
        tg,
        card,
        include_inline_poster,
        MpNamingTemplates::default(),
    )
}

pub(crate) fn render_emby_telegram_rich_html_with_mp(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
    mp: MpNamingTemplates<'_>,
) -> String {
    let (vars, _) = build_emby_common_vars(card, include_inline_poster, mp);
    let raw_html_vars = emby_raw_html_vars();
    let custom = tg
        .custom_rich_templates
        .get("emby_event")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            tg.custom_templates
                .get("emby_event")
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
    let tpl =
        custom.unwrap_or_else(|| rich_html_preset_template_for(&tg.template_preset, "emby_event"));
    let rendered = render_template_str(tpl, &vars, &raw_html_vars);
    if include_inline_poster && !rendered.to_ascii_lowercase().contains("<img") {
        format!(
            "<img src=\"tg://photo?id=poster\" alt=\"海报\"/>\n{}",
            rendered
        )
    } else {
        rendered
    }
}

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
    let overview = if card.overview.trim().is_empty() {
        String::new()
    } else {
        truncate_chars_with_ellipsis(card.overview.trim(), TELEGRAM_OVERVIEW_MAX_CHARS)
    };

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

pub(crate) fn render_emby_telegram_markdown_v2(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
) -> String {
    render_emby_telegram_markdown_v2_with_mp(tg, card, MpNamingTemplates::default())
}

pub(crate) fn render_emby_telegram_markdown_v2_with_mp(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    mp: MpNamingTemplates<'_>,
) -> String {
    if let Some(custom) = tg
        .custom_templates
        .get("emby_event")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if custom.contains('<') && custom.contains('>') {
            let rendered_html = render_emby_telegram_html_with_mp(tg, card, mp);
            return html_to_telegram_markdown_v2(&rendered_html);
        }
    }

    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let now = Local::now();
    let ts = if card.timestamp.trim().is_empty() {
        now.format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let ts_token = format_tg_time_markdown_v2(now.timestamp(), &ts);
    let rating_str = card.rating.and_then(format_emby_rating).unwrap_or_default();
    let overview = if card.overview.trim().is_empty() {
        String::new()
    } else {
        truncate_chars_with_ellipsis(card.overview.trim(), TELEGRAM_OVERVIEW_MAX_CHARS)
    };

    if tg.template_preset.trim() == "minimal" {
        let mut row = format!("*{} {}*", icon, escape_telegram_markdown_v2(&header_name));
        if !card.library_name.trim().is_empty() {
            row.push_str(&format!(
                " · 📂 {}",
                escape_telegram_markdown_v2(card.library_name.trim())
            ));
        }
        if !rating_str.is_empty() {
            row.push_str(&format!(
                " · ⭐ `{}`",
                escape_telegram_markdown_v2_code(&rating_str)
            ));
        }
        return row;
    }

    let mut lines = vec![format!(
        "*{} 新入库 · {}*",
        icon,
        escape_telegram_markdown_v2(&header_name)
    )];
    let mut meta = Vec::new();
    if !rating_str.is_empty() {
        meta.push(format!(
            "⭐ `{}`",
            escape_telegram_markdown_v2_code(&rating_str)
        ));
    }
    meta.push(escape_telegram_markdown_v2(kind_cn));
    if !card.library_name.trim().is_empty() {
        meta.push(format!(
            "📂 {}",
            escape_telegram_markdown_v2(card.library_name.trim())
        ));
    }
    if !card.tmdb_id.trim().is_empty() {
        meta.push(format!(
            "TMDB `{}`",
            escape_telegram_markdown_v2_code(card.tmdb_id.trim())
        ));
    }
    if tg.template_preset.trim() == "detailed" && !card.imdb_id.trim().is_empty() {
        meta.push(format!(
            "IMDb `{}`",
            escape_telegram_markdown_v2_code(card.imdb_id.trim())
        ));
    }
    lines.push(meta.join(" · "));
    if tg.template_preset.trim() == "detailed" && !card.item_path.trim().is_empty() {
        lines.push(format!(
            "📁 `{}`",
            escape_telegram_markdown_v2_code(card.item_path.trim())
        ));
    }
    if !overview.is_empty() {
        lines.push(String::new());
        let ov_lines: Vec<String> = overview.lines().map(escape_telegram_markdown_v2).collect();
        lines.push(wrap_markdown_v2_blockquote(&ov_lines, true));
    }
    lines.push(format!("_🕒 {}_", ts_token));
    lines.join("\n")
}
