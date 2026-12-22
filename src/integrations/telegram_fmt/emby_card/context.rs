use super::super::escaping::{escape_telegram_html, format_tg_time_html};
use super::super::{MpNamingTemplates, TELEGRAM_OVERVIEW_MAX_CHARS};
use super::links::{resolve_emby_imdb_url, resolve_emby_play_url, resolve_emby_tmdb_url};
use crate::integrations::notifications::{
    build_emby_header_parts, format_emby_rating, truncate_chars_with_ellipsis, EmbyMediaNotifyCard,
};
use crate::models::{parse_media_specs_with_templates, ParsedMediaSpecs};
use chrono::Local;
use std::collections::{HashMap, HashSet};

pub(super) fn format_emby_overview(card: &EmbyMediaNotifyCard) -> String {
    if card.overview.trim().is_empty() {
        String::new()
    } else {
        truncate_chars_with_ellipsis(card.overview.trim(), TELEGRAM_OVERVIEW_MAX_CHARS)
    }
}

fn format_spec_pills(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|t| format!("<code>{}</code>", escape_telegram_html(t)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn resolve_emby_specs(card: &EmbyMediaNotifyCard, mp: MpNamingTemplates<'_>) -> ParsedMediaSpecs {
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
    specs
}

pub(in super::super) fn build_emby_common_vars(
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
    let overview = format_emby_overview(card);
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

    let specs = resolve_emby_specs(card, mp);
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

pub(super) fn emby_raw_html_vars() -> HashSet<&'static str> {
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
