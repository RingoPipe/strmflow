use super::apply_template_tokens_rule;
use crate::filemanager::types::{FmBatchRenameRule, FmRenameTemplateToken};
use std::collections::HashMap;

fn tok_field(key: &str, prefix: &str, suffix: &str, optional: bool) -> FmRenameTemplateToken {
    FmRenameTemplateToken {
        kind: "field".into(),
        value: key.into(),
        prefix: prefix.into(),
        suffix: suffix.into(),
        optional,
    }
}

fn tok_text(text: &str) -> FmRenameTemplateToken {
    FmRenameTemplateToken {
        kind: "text".into(),
        value: text.into(),
        prefix: String::new(),
        suffix: String::new(),
        optional: false,
    }
}

fn base_template_rule(tokens: Vec<FmRenameTemplateToken>) -> FmBatchRenameRule {
    FmBatchRenameRule {
        mode: "template".into(),
        find: String::new(),
        replace: String::new(),
        use_regex: false,
        case_sensitive: false,
        include_ext: false,
        prefix: String::new(),
        suffix: String::new(),
        trim_start: 0,
        trim_end: 0,
        title: String::new(),
        season: None,
        ep_offset: 0,
        ep_pad: 2,
        keep_tags: false,
        start_num: 1,
        step: 1,
        template: String::new(),
        template_tokens: tokens,
        field_overrides: HashMap::new(),
    }
}

#[test]
fn test_template_tokens_auto_extract_and_omit_empty_optional_blocks() {
    let mut rule = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("year", " (", ")", true),
        tok_text(" - "),
        tok_field("season_episode", "", "", true),
        tok_field("resolution", " - ", "", true),
        tok_field("video_codec", ".", "", true),
        tok_field("audio_codec", ".", "", true),
        tok_field("custom", ".", "", true),
        tok_field("release_group", ".", "", true),
        tok_field("ext", "", "", false),
    ]);

    let out = apply_template_tokens_rule(
        "[LoliHouse] Frieren S01E05 1080p x265 FLAC",
        ".mkv",
        0,
        &rule,
    );
    assert_eq!(out, "Frieren - S01E05 - 1080p.HEVC.FLAC.LoliHouse.mkv");

    // User overrides custom placeholder and missing year across the batch
    rule.field_overrides.insert("year".into(), "2023".into());
    rule.field_overrides.insert("custom".into(), "BDRip".into());
    let out_override = apply_template_tokens_rule(
        "[LoliHouse] Frieren S01E05 1080p x265 FLAC",
        ".mkv",
        0,
        &rule,
    );
    assert_eq!(
        out_override,
        "Frieren (2023) - S01E05 - 1080p.HEVC.FLAC.BDRip.LoliHouse.mkv"
    );
}

#[test]
fn test_template_tokens_omit_missing_optional_fields_cleanly() {
    let rule = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("year", " (", ")", true),
        tok_field("resolution", " - ", "", true),
        tok_field("video_codec", ".", "", true),
        tok_field("release_group", ".", "", true),
        tok_field("ext", "", "", false),
    ]);
    let out = apply_template_tokens_rule("Spirited Away (2001) 1080p", ".mp4", 0, &rule);
    assert_eq!(out, "Spirited Away (2001) - 1080p.mp4");
}

#[test]
fn test_template_mode_preserves_detected_season_and_honors_override() {
    let mut rule = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("season_episode", " - ", "", true),
        tok_field("ext", "", "", false),
    ]);
    // Even if a stale caller sends episode-tab season=1, template mode keeps detected S02
    rule.season = Some(1);
    let kept = apply_template_tokens_rule("Show S02E05", ".mkv", 0, &rule);
    assert_eq!(kept, "Show - S02E05.mkv");

    // Explicit field_overrides["season"] overrides detected season
    rule.field_overrides.insert("season".into(), "S03".into());
    let overridden = apply_template_tokens_rule("Show S02E05", ".mkv", 0, &rule);
    assert_eq!(overridden, "Show - S03E05.mkv");
}

#[test]
fn test_template_mode_saturating_arithmetic_handles_extreme_values() {
    let mut rule = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("season_episode", " - ", "", true),
        tok_field("index", " #", "", false),
        tok_field("ext", "", "", false),
    ]);
    rule.ep_offset = i32::MAX;
    rule.start_num = usize::MAX;
    rule.step = usize::MAX;
    let out = apply_template_tokens_rule("Show S01E05", ".mkv", 2, &rule);
    assert_eq!(out, format!("Show - S01E{} #{}.mkv", i32::MAX, usize::MAX));

    rule.ep_offset = i32::MIN;
    let out_neg = apply_template_tokens_rule("Show S01E05", ".mkv", 0, &rule);
    assert_eq!(out_neg, format!("Show - S01E00 #{}.mkv", usize::MAX));
}

#[test]
fn test_template_mode_preserves_dotfiles_and_bracketed_years() {
    let rule = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("year", " (", ")", true),
        tok_field("season_episode", " - ", "", true),
        tok_field("ext", "", "", false),
    ]);
    assert_eq!(
        apply_template_tokens_rule(".gitignore", "", 0, &rule),
        ".gitignore"
    );
    assert_eq!(
        apply_template_tokens_rule("Spirited Away [2001] 1080p", ".mkv", 0, &rule),
        "Spirited Away (2001).mkv"
    );
}
