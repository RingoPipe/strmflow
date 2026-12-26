use super::media::split_stem_ext;
use super::transforms::{apply_episode_rule, apply_sequence_rule};
use super::{
    compute_batch_rename_preview, compute_batch_rename_preview_with_limit, parse_episode_parts,
    LOCAL_MAX_FILENAME_BYTES,
};
use crate::filemanager::types::{FmBatchRenameItemInput, FmBatchRenameRule, FmRenameTemplateToken};
use std::collections::HashMap;

fn base_rule(mode: &str) -> FmBatchRenameRule {
    FmBatchRenameRule {
        mode: mode.into(),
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
        template_tokens: Vec::new(),
        field_overrides: HashMap::new(),
    }
}

#[test]
fn test_split_stem_ext_keeps_multi_dot_subtitles_and_dotfiles() {
    assert_eq!(
        split_stem_ext("Show.S01E01.zh-Hans.ass", false),
        ("Show.S01E01".into(), ".zh-Hans.ass".into())
    );
    assert_eq!(
        split_stem_ext("Movie.2020.zh-Hant.srt", false),
        ("Movie.2020".into(), ".zh-Hant.srt".into())
    );
    assert_eq!(
        split_stem_ext("Show.S01E01.en.forced.srt", false),
        ("Show.S01E01".into(), ".en.forced.srt".into())
    );
    assert_eq!(
        split_stem_ext(".gitignore", false),
        (".gitignore".into(), String::new())
    );
    assert_eq!(
        split_stem_ext("Show.S01E01.zh-Hans.mkv", false),
        ("Show.S01E01.zh-Hans".into(), ".mkv".into())
    );
}

#[test]
fn test_parse_episode_parts_ignores_bracketed_years_1900_to_2099() {
    let (title, season, ep, tail) = parse_episode_parts("Spirited Away [2001] 1080p");
    assert_eq!(title, "Spirited Away [2001] 1080p");
    assert_eq!(season, None);
    assert_eq!(ep, None);
    assert_eq!(tail, "");

    let (_, _, ep_1999, _) = parse_episode_parts("Matrix [1999]");
    assert_eq!(ep_1999, None);

    let (ep_title, _, ep_05, _) = parse_episode_parts("[SubGroup] Show [05] [1080p]");
    assert_eq!(ep_title, "[SubGroup] Show");
    assert_eq!(ep_05, Some(5));

    let (_, _, ep_2001_explicit, _) = parse_episode_parts("Show EP2001");
    assert_eq!(ep_2001_explicit, Some(2001));
}

#[test]
fn test_episode_and_sequence_rules_saturate_on_extreme_offsets_and_steps() {
    let mut ep_rule = base_rule("episode");
    ep_rule.ep_offset = i32::MAX;
    let ep_out = apply_episode_rule("Show S01E05", ".mkv", 0, &ep_rule);
    assert_eq!(ep_out, format!("Show S01E{}.mkv", i32::MAX));

    let mut seq_rule = base_rule("sequence");
    seq_rule.start_num = usize::MAX;
    seq_rule.step = usize::MAX;
    let seq_out = apply_sequence_rule("Clip", ".mkv", 3, &seq_rule);
    assert_eq!(seq_out, format!("Clip {}.mkv", usize::MAX));
}

#[test]
fn test_local_212_byte_utf8_ceiling_flags_long_cjk_targets() {
    let cjk_69 = "测".repeat(69);
    let ok_name = format!("{}a.mkv", cjk_69);
    assert_eq!(ok_name.len(), 212);

    let too_long_name = format!("{}ab.mkv", cjk_69);
    assert_eq!(too_long_name.len(), 213);

    let items = [
        FmBatchRenameItemInput {
            id: "1".into(),
            name: "short1.mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
        FmBatchRenameItemInput {
            id: "2".into(),
            name: "short2.mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
    ];
    let siblings = HashMap::new();

    let mut rule_ok = base_rule("replace");
    rule_ok.find = "short1".into();
    rule_ok.replace = format!("{}a", cjk_69);
    let rows_ok = compute_batch_rename_preview_with_limit(
        &items[..1],
        &rule_ok,
        &siblings,
        Some(LOCAL_MAX_FILENAME_BYTES),
    )
    .unwrap();
    assert_eq!(rows_ok[0].new_name.len(), 212);
    assert!(rows_ok[0].conflict.is_none());

    let mut rule_long = base_rule("replace");
    rule_long.find = "short2".into();
    rule_long.replace = format!("{}ab", cjk_69);
    let rows_long = compute_batch_rename_preview_with_limit(
        &items[1..],
        &rule_long,
        &siblings,
        Some(LOCAL_MAX_FILENAME_BYTES),
    )
    .unwrap();
    assert_eq!(rows_long[0].new_name.len(), 213);
    assert!(rows_long[0]
        .conflict
        .as_deref()
        .is_some_and(|c| c.contains("212")));

    // Cloud preview (no local limit) allows 213-byte UTF-8 name
    let rows_cloud =
        compute_batch_rename_preview_with_limit(&items[1..], &rule_long, &siblings, None).unwrap();
    assert!(rows_cloud[0].conflict.is_none());
}

#[test]
fn test_local_212_byte_limit_ignores_unchanged_220_byte_file() {
    let unchanged_220 = format!("{}.mkv", "a".repeat(216));
    assert_eq!(unchanged_220.len(), 220);

    let items = [
        FmBatchRenameItemInput {
            id: "1".into(),
            name: unchanged_220.clone(),
            is_dir: false,
            parent_id: "p1".into(),
        },
        FmBatchRenameItemInput {
            id: "2".into(),
            name: "old_ep.mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
    ];
    let mut rule = base_rule("replace");
    rule.find = "old_".into();
    rule.replace = "new_".into();

    let rows = compute_batch_rename_preview_with_limit(
        &items,
        &rule,
        &HashMap::new(),
        Some(LOCAL_MAX_FILENAME_BYTES),
    )
    .unwrap();

    assert_eq!(rows[0].new_name, unchanged_220);
    assert!(!rows[0].changed);
    assert!(rows[0].conflict.is_none());

    assert_eq!(rows[1].new_name, "new_ep.mkv");
    assert!(rows[1].changed);
    assert!(rows[1].conflict.is_none());
}

#[test]
fn test_template_preview_preserves_bilingual_subtitle_suffix_and_avoids_release_group_misparse() {
    let items = vec![FmBatchRenameItemInput {
        id: "1".into(),
        name: "Frieren.S01E05.zh-Hans.ass".into(),
        is_dir: false,
        parent_id: "p1".into(),
    }];
    let mut rule = base_rule("template");
    rule.template_tokens = vec![
        FmRenameTemplateToken {
            kind: "field".into(),
            value: "title".into(),
            prefix: String::new(),
            suffix: String::new(),
            optional: false,
        },
        FmRenameTemplateToken {
            kind: "field".into(),
            value: "season_episode".into(),
            prefix: " - ".into(),
            suffix: String::new(),
            optional: true,
        },
        FmRenameTemplateToken {
            kind: "field".into(),
            value: "release_group".into(),
            prefix: ".".into(),
            suffix: String::new(),
            optional: true,
        },
        FmRenameTemplateToken {
            kind: "field".into(),
            value: "ext".into(),
            prefix: String::new(),
            suffix: String::new(),
            optional: false,
        },
    ];
    let rows = compute_batch_rename_preview(&items, &rule, &HashMap::new()).unwrap();
    assert_eq!(rows[0].new_name, "Frieren - S01E05.zh-Hans.ass");
}

#[test]
fn test_classify_media_kind_all_categories_and_case_insensitivity() {
    use super::classify_media_kind;

    assert_eq!(
        classify_media_kind("Season 01", true),
        (String::new(), "dir".into())
    );
    assert_eq!(
        classify_media_kind("Movie.STRM", false),
        (".strm".into(), "strm".into())
    );
    assert_eq!(
        classify_media_kind("Episode.MKV", false),
        (".mkv".into(), "video".into())
    );
    assert_eq!(
        classify_media_kind("Sub.VTT", false),
        (".vtt".into(), "subtitle".into())
    );
    assert_eq!(
        classify_media_kind("Poster.JPG", false),
        (".jpg".into(), "image".into())
    );
    assert_eq!(
        classify_media_kind("movie.nfo", false),
        (".nfo".into(), "text".into())
    );
    assert_eq!(
        classify_media_kind("archive.zip", false),
        (".zip".into(), "other".into())
    );
    assert_eq!(
        classify_media_kind("README", false),
        (String::new(), "other".into())
    );
}

#[test]
fn test_parse_episode_parts_tech_units_chinese_markers_and_non_episodes() {
    // Technical bracketed units must not be treated as episode numbers.
    for stem in [
        "Movie [10bit] 1080p",
        "Clip [60fps]",
        "Film [1080p]",
        "Film [4k]",
        "Audio [2ch]",
        "Sample [500mb]",
        "Track [48khz]",
    ] {
        let (title, season, ep, tail) = parse_episode_parts(stem);
        assert_eq!(title, stem, "stem={stem}");
        assert_eq!(season, None, "stem={stem}");
        assert_eq!(ep, None, "stem={stem}");
        assert_eq!(tail, "", "stem={stem}");
    }

    // Chinese episode variants.
    let (title, season, ep, tail) = parse_episode_parts("番剧 第 12 話 [1080p]");
    assert_eq!(title, "番剧");
    assert_eq!(season, None);
    assert_eq!(ep, Some(12));
    assert_eq!(tail, "[1080p]");

    let (title2, _, ep2, _) = parse_episode_parts("动画.第07回");
    assert_eq!(title2, "动画");
    assert_eq!(ep2, Some(7));

    // Dash-separated episode number.
    let (title3, _, ep3, tail3) = parse_episode_parts("Anime - 04 [HEVC]");
    assert_eq!(title3, "Anime");
    assert_eq!(ep3, Some(4));
    assert_eq!(tail3, "[HEVC]");
}

#[test]
fn test_split_stem_ext_dirs_trailing_dots_and_chained_subtitle_tags() {
    assert_eq!(
        split_stem_ext("Show.S01.1080p", true),
        ("Show.S01.1080p".into(), String::new())
    );
    assert_eq!(
        split_stem_ext("trailing.", false),
        ("trailing.".into(), String::new())
    );
    assert_eq!(
        split_stem_ext("noext", false),
        ("noext".into(), String::new())
    );
    assert_eq!(
        split_stem_ext("Show.ja.default.sdh.srt", false),
        ("Show".into(), ".ja.default.sdh.srt".into())
    );
    // Dotfile with subtitle extension stops before index 0 so stem stays non-empty.
    assert_eq!(
        split_stem_ext(".zh.srt", false),
        (".zh".into(), ".srt".into())
    );
}

#[test]
fn test_rename_transforms_affix_replace_episode_sequence_and_unknown_mode() {
    let items = [
        FmBatchRenameItemInput {
            id: "1".into(),
            name: "测试文件名.mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
        FmBatchRenameItemInput {
            id: "2".into(),
            name: "Folder.v1".into(),
            is_dir: true,
            parent_id: "p1".into(),
        },
    ];
    let siblings = HashMap::new();

    // Affix mode with Unicode trimming and excessive trim bounds.
    let mut affix = base_rule("affix");
    affix.prefix = "[HD] ".into();
    affix.suffix = "_fix".into();
    affix.trim_start = 1;
    affix.trim_end = 1;
    let rows = compute_batch_rename_preview(&items[..1], &affix, &siblings).unwrap();
    assert_eq!(rows[0].new_name, "[HD] 试文件_fix.mkv");

    affix.trim_start = 99;
    affix.trim_end = 99;
    let rows_trimmed = compute_batch_rename_preview(&items[..1], &affix, &siblings).unwrap();
    assert_eq!(rows_trimmed[0].new_name, "[HD] _fix.mkv");

    // Replace mode with include_ext, directory, empty find, and invalid regex error.
    let mut rep = base_rule("replace");
    rep.find = ".mkv".into();
    rep.replace = ".mp4".into();
    rep.include_ext = true;
    rep.case_sensitive = true;
    let rep_rows = compute_batch_rename_preview(&items[..1], &rep, &siblings).unwrap();
    assert_eq!(rep_rows[0].new_name, "测试文件名.mp4");

    let mut rep_dir = base_rule("replace");
    rep_dir.find = ".v1".into();
    rep_dir.replace = ".v2".into();
    rep_dir.case_sensitive = true;
    let dir_rows = compute_batch_rename_preview(&items[1..], &rep_dir, &siblings).unwrap();
    assert_eq!(dir_rows[0].new_name, "Folder.v2");

    let mut bad_re = base_rule("replace");
    bad_re.find = "[unclosed".into();
    bad_re.use_regex = true;
    assert!(compute_batch_rename_preview(&items[..1], &bad_re, &siblings).is_err());

    // Episode mode with dot-prefixed tags, negative offset clamp, fallback idx+1, blank template.
    let mut ep = base_rule("episode");
    ep.ep_offset = -50;
    ep.keep_tags = true;
    ep.template = "   ".into();
    assert_eq!(
        apply_episode_rule("Show.S02E03.1080p", ".mkv", 0, &ep),
        "Show S02E00.1080p.mkv"
    );
    ep.ep_offset = 0;
    assert_eq!(
        apply_episode_rule("PlainClip", ".mkv", 4, &ep),
        "PlainClip S01E05.mkv"
    );

    // Sequence mode with step=0 clamped to 1, custom title, and blank template fallback.
    let mut seq = base_rule("sequence");
    seq.title = "  Album  ".into();
    seq.start_num = 10;
    seq.step = 0;
    seq.ep_pad = 3;
    seq.template = String::new();
    assert_eq!(
        apply_sequence_rule("raw", ".flac", 2, &seq),
        "Album 012.flac"
    );

    // Unknown mode keeps original name unchanged.
    let unknown = base_rule("unsupported_mode");
    let unk_rows = compute_batch_rename_preview(&items[..1], &unknown, &siblings).unwrap();
    assert_eq!(unk_rows[0].new_name, "测试文件名.mkv");
    assert!(!unk_rows[0].changed);
}

#[test]
fn test_mark_rename_conflicts_handles_invalid_names_siblings_cyclic_swaps_and_cross_parent() {
    use std::collections::HashSet;

    // Invalid target name is flagged.
    let invalid_items = [FmBatchRenameItemInput {
        id: "1".into(),
        name: "a.mkv".into(),
        is_dir: false,
        parent_id: "p1".into(),
    }];
    let mut invalid_rule = base_rule("replace");
    invalid_rule.find = "a".into();
    invalid_rule.replace = "bad/name".into();
    let invalid_rows =
        compute_batch_rename_preview(&invalid_items, &invalid_rule, &HashMap::new()).unwrap();
    assert!(invalid_rows[0]
        .conflict
        .as_deref()
        .is_some_and(|c| c.contains("不合法")));

    // Existing non-batch sibling causes conflict, whereas cyclic swap within batch does not.
    let swap_items = [
        FmBatchRenameItemInput {
            id: "1".into(),
            name: "ep1.mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
        FmBatchRenameItemInput {
            id: "2".into(),
            name: "ep2.mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
    ];
    let mut siblings = HashMap::new();
    siblings.insert(
        "p1".to_string(),
        HashSet::from(["ep1.mkv".into(), "ep2.mkv".into(), "ep3.mkv".into()]),
    );
    let mut shift_rule = base_rule("sequence");
    shift_rule.title = "ep".into();
    shift_rule.start_num = 2;
    shift_rule.ep_pad = 1;
    shift_rule.template = "{title}{num}{ext}".into();
    let shift_rows = compute_batch_rename_preview(&swap_items, &shift_rule, &siblings).unwrap();
    // ep1 -> ep2 is part of batch (no conflict); ep2 -> ep3 collides with external sibling ep3.mkv.
    assert_eq!(shift_rows[0].new_name, "ep2.mkv");
    assert!(shift_rows[0].conflict.is_none());
    assert_eq!(shift_rows[1].new_name, "ep3.mkv");
    assert!(shift_rows[1]
        .conflict
        .as_deref()
        .is_some_and(|c| c.contains("同名文件")));

    // Identical target names in distinct parent directories do not conflict with each other.
    let cross_parent_items = [
        FmBatchRenameItemInput {
            id: "1".into(),
            name: "a.mkv".into(),
            is_dir: false,
            parent_id: "dir_a".into(),
        },
        FmBatchRenameItemInput {
            id: "2".into(),
            name: "b.mkv".into(),
            is_dir: false,
            parent_id: "dir_b".into(),
        },
    ];
    let mut same_rule = base_rule("sequence");
    same_rule.template = "cover{ext}".into();
    let cross_rows =
        compute_batch_rename_preview(&cross_parent_items, &same_rule, &HashMap::new()).unwrap();
    assert!(cross_rows.iter().all(|r| r.conflict.is_none()));
}
