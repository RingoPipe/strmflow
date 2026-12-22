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
