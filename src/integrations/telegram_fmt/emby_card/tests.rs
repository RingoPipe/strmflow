use super::*;
use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::integrations::telegram_fmt::MpNamingTemplates;
use crate::models::TelegramChannelConfig;

fn sample_card() -> EmbyMediaNotifyCard {
    EmbyMediaNotifyCard {
        media_kind: "movie".to_string(),
        title: "Dune: Part Two".to_string(),
        year: Some(2024),
        rating: Some(8.6),
        library_name: "4K Movies".to_string(),
        tmdb_id: "693134".to_string(),
        imdb_id: "tt15239678".to_string(),
        overview: "Paul Atreides unites with the Fremen.".to_string(),
        item_path: "/media/Dune.Part.Two.2024.2160p.WEB-DL.H265.HDR.Atmos.strm".to_string(),
        public_link: "https://emby.example.com/".to_string(),
        item_id: "42".to_string(),
        timestamp: "2026-01-01 12:00:00".to_string(),
        ..Default::default()
    }
}

#[test]
fn resolve_emby_urls_validate_schemes_and_ids() {
    let card = sample_card();
    assert_eq!(
        resolve_emby_play_url(&card),
        "https://emby.example.com/web/index.html#!/item?id=42"
    );
    assert_eq!(
        resolve_emby_tmdb_url(&card),
        "https://www.themoviedb.org/movie/693134"
    );
    assert_eq!(
        resolve_emby_imdb_url(&card),
        "https://www.imdb.com/title/tt15239678/"
    );

    let invalid = EmbyMediaNotifyCard {
        media_kind: "episode".to_string(),
        public_link: "ftp://invalid".to_string(),
        tmdb_id: "abc".to_string(),
        imdb_id: "12345".to_string(),
        ..Default::default()
    };
    assert!(resolve_emby_play_url(&invalid).is_empty());
    assert!(resolve_emby_tmdb_url(&invalid).is_empty());
    assert!(resolve_emby_imdb_url(&invalid).is_empty());
}

#[test]
fn build_emby_common_vars_populates_links_and_specs() {
    let card = sample_card();
    let (vars, unix_ts) = build_emby_common_vars(&card, true, MpNamingTemplates::default());

    assert!(unix_ts > 0);
    assert_eq!(vars.get("has_ids").map(String::as_str), Some("1"));
    assert_eq!(vars.get("both_ids").map(String::as_str), Some("1"));
    assert_eq!(
        vars.get("poster_html").map(String::as_str),
        Some("<img src=\"tg://photo?id=poster\" alt=\"海报\"/>")
    );
    assert!(vars
        .get("title_link_html")
        .is_some_and(|v| v.contains("https://emby.example.com/web/index.html#!/item?id=42")));
    assert_eq!(vars.get("has_media_specs").map(String::as_str), Some("1"));
}

#[test]
fn render_emby_rich_markdown_covers_presets_and_poster() {
    let card = sample_card();

    let minimal_tg = TelegramChannelConfig {
        template_preset: "minimal".to_string(),
        ..Default::default()
    };
    let minimal = render_emby_telegram_rich_markdown(&minimal_tg, &card, true);
    assert!(minimal.starts_with("![海报](tg://photo?id=poster)"));
    assert!(minimal.contains("4K Movies"));
    assert!(minimal.contains("⭐ 8.6"));

    let detailed_tg = TelegramChannelConfig {
        template_preset: "detailed".to_string(),
        ..Default::default()
    };
    let detailed = render_emby_telegram_rich_markdown(&detailed_tg, &card, false);
    assert!(detailed.contains("| 类型 | 媒体库 | 评分 |"));
    assert!(detailed.contains("TMDB `693134`"));
    assert!(detailed.contains("IMDb `tt15239678`"));
    assert!(detailed.contains("---"));

    let default_tg = TelegramChannelConfig::default();
    let default_md = render_emby_telegram_rich_markdown(&default_tg, &card, false);
    assert!(default_md.contains("新入库"));
    assert!(default_md.contains("Paul Atreides"));
}

#[test]
fn render_emby_markdown_v2_covers_presets_and_custom_html_fallback() {
    let card = sample_card();

    let minimal_tg = TelegramChannelConfig {
        template_preset: "minimal".to_string(),
        ..Default::default()
    };
    let minimal = render_emby_telegram_markdown_v2(&minimal_tg, &card);
    assert!(minimal.contains("4K Movies"));
    assert!(minimal.contains("⭐ `8.6"));

    let detailed_tg = TelegramChannelConfig {
        template_preset: "detailed".to_string(),
        ..Default::default()
    };
    let detailed = render_emby_telegram_markdown_v2(&detailed_tg, &card);
    assert!(detailed.contains("IMDb `tt15239678`"));
    assert!(detailed.contains("📁 `/media/Dune.Part.Two"));

    let mut custom_tg = TelegramChannelConfig::default();
    custom_tg
        .custom_templates
        .insert("emby_event".to_string(), "<b>{{title}}</b>".to_string());
    let custom = render_emby_telegram_markdown_v2(&custom_tg, &card);
    assert!(custom.contains("*Dune: Part Two*"));
}
