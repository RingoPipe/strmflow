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

#[test]
fn test_template_mode_edge_cases_empty_tokens_overrides_sanitization_and_clamping() {
    // Empty template_tokens returns original stem + ext unchanged.
    let empty_rule = base_template_rule(Vec::new());
    assert_eq!(
        apply_template_tokens_rule("Raw.Title", ".mkv", 0, &empty_rule),
        "Raw.Title.mkv"
    );

    // Non-optional empty field preserves its prefix/suffix, while optional empty field is omitted.
    let mut rule = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("unknown_key", "[", "]", false),
        tok_field("year", " (", ")", true),
        tok_field("season_episode", " - ", "", true),
        tok_field("index", " #", "", false),
        tok_field("ext", "", "", false),
    ]);
    rule.ep_pad = 0; // clamps to 1
    rule.step = 0; // clamps to 1
    rule.start_num = 5;
    // Episode without season defaults to S01 in season_episode.
    assert_eq!(
        apply_template_tokens_rule("Anime EP03", ".mkv", 2, &rule),
        "Anime[] - S01E3 #7.mkv"
    );

    // ext override without leading dot auto-prepends '.'; blank override falls back to auto value.
    rule.ep_pad = 99; // clamps to 6
    rule.field_overrides.insert("ext".into(), "mp4".into());
    rule.field_overrides.insert("title".into(), "   ".into());
    assert_eq!(
        apply_template_tokens_rule("Show S02E04", ".mkv", 0, &rule),
        "Show[] - S02E000004 #000005.mp4"
    );

    // Illegal path characters and control chars are stripped, and repeated spaces are collapsed.
    let sanitize_rule = base_template_rule(vec![
        tok_text("  Bad:/\\*?\"<>|\x07   Name  "),
        tok_field("ext", "", "", false),
    ]);
    assert_eq!(
        apply_template_tokens_rule("ignored", ".mkv", 0, &sanitize_rule),
        "Bad Name .mkv"
    );
    let outer_trim_rule = base_template_rule(vec![tok_text("  Clean:/\\*?\"<>|\x07   Title  ")]);
    assert_eq!(
        apply_template_tokens_rule("ignored", "", 0, &outer_trim_rule),
        "Clean Title"
    );

    // Technical suffixes like -1080p or -HEVC must not be misparsed as release_group.
    let group_rule = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("release_group", ".", "", true),
        tok_field("ext", "", "", false),
    ]);
    assert_eq!(
        apply_template_tokens_rule("Movie.2024.1080p-HEVC", ".mkv", 0, &group_rule),
        "Movie.mkv"
    );
}

#[test]
fn test_template_normalizers_cover_resolution_codecs_sources_and_subtitle_tags() {
    let rule = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("resolution", ".", "", true),
        tok_field("source", ".", "", true),
        tok_field("video_codec", ".", "", true),
        tok_field("audio_codec", ".", "", true),
        tok_field("subtitle_tag", ".", "", true),
        tok_field("release_group", "-", "", true),
        tok_field("ext", "", "", false),
    ]);

    assert_eq!(
        apply_template_tokens_rule(
            "[Fansub] Dune 2021 4K Blu-Ray H.265 TrueHD.Atmos 简繁日内封-CHD",
            ".mkv",
            0,
            &rule,
        ),
        "Dune.2160p.BluRay.HEVC.TrueHD.简繁日内封-CHD.mkv"
    );
    assert_eq!(
        apply_template_tokens_rule(
            "Clip.UHD.REMUX.AV1.DTS-HD.MA.CHS&CHT-FRDS",
            ".mkv",
            0,
            &rule,
        ),
        "Clip.2160p.REMUX.AV1.DTS-HD.CHS&CHT-FRDS.mkv"
    );
    assert_eq!(
        apply_template_tokens_rule("Show.720p.WEB-DL.x264.DDP5.1.JPSC-GroupA", ".mkv", 0, &rule,),
        "Show.720p.WEB-DL.H.264.EAC3.JPSC-GroupA.mkv"
    );
    assert_eq!(
        apply_template_tokens_rule("Clip.1080i.WEBRip.VP9.DD5.1.BIG5", ".mkv", 0, &rule,),
        "Clip.1080i.WEBRip.VP9.AC3.BIG5.mkv"
    );
    assert_eq!(
        apply_template_tokens_rule("Clip.480p.DVDRip.MPEG2.Opus.GB", ".mkv", 0, &rule,),
        "Clip.480p.DVDRip.MPEG2.Opus.GB.mkv"
    );
    assert_eq!(
        apply_template_tokens_rule("[SubGrp] Film.BDR.AVC.Atmos.1080p-DL", ".mkv", 0, &rule,),
        "Film.1080p.BDRip.H.264.Atmos-SubGrp.mkv"
    );
    assert_eq!(
        apply_template_tokens_rule("[SubGrp] Film.HDTV.AAC.720p-x264", ".mkv", 0, &rule,),
        "Film.720p.HDTV.H.264.AAC-SubGrp.mkv"
    );
    assert_eq!(
        apply_template_tokens_rule("Film.BDRip.DTS", ".mkv", 0, &rule),
        "Film.BDRip.DTS.mkv"
    );
    assert_eq!(
        apply_template_tokens_rule("Film.BDRip.E-AC-3", ".mkv", 0, &rule),
        "Film.BDRip.EAC3.mkv"
    );
}

#[test]
fn test_template_season_override_variants_ext_dot_handling_and_title_fallback() {
    let mut rule = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("season_episode", " ", "", true),
        tok_field("ext", "", "", false),
    ]);

    rule.field_overrides.insert("season".into(), " s4 ".into());
    rule.field_overrides.insert("ext".into(), ".ass".into());
    assert_eq!(
        apply_template_tokens_rule("Show S01E02", ".mkv", 0, &rule),
        "Show S04E02.ass"
    );

    // Invalid season override falls back to detected season from filename.
    rule.field_overrides
        .insert("season".into(), "invalid".into());
    rule.field_overrides.insert("ext".into(), "   ".into());
    assert_eq!(
        apply_template_tokens_rule("Show S07E09", ".mkv", 0, &rule),
        "Show S07E09.mkv"
    );

    // Plain numeric season override is accepted.
    rule.field_overrides.insert("season".into(), "12".into());
    assert_eq!(
        apply_template_tokens_rule("Show S07E09", ".mkv", 0, &rule),
        "Show S12E09.mkv"
    );

    // Stem consisting only of tags falls back to raw trimmed stem instead of empty title.
    let title_only = base_template_rule(vec![
        tok_field("title", "", "", false),
        tok_field("ext", "", "", false),
    ]);
    assert_eq!(
        apply_template_tokens_rule("[Group]", ".mkv", 0, &title_only),
        "[Group].mkv"
    );
}
