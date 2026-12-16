use super::super::*;
use super::*;
use crate::db::Database;
use crate::models::*;
use std::collections::HashMap;

#[test]
fn test_smart_batch_rename_episode_regex_and_conflict_detection() {
    let items = vec![
        FmBatchRenameItemInput {
            id: "1".into(),
            name: "[LoliHouse] 葬送的芙莉莲 - 01 [1080p].mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
        FmBatchRenameItemInput {
            id: "2".into(),
            name: "[LoliHouse] 葬送的芙莉莲 - 02 [1080p].mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
    ];
    let mut siblings = HashMap::new();
    siblings.insert(
        "p1".to_string(),
        items.iter().map(|i| i.name.clone()).collect(),
    );

    // 1. Episode template formatting with season & offset
    let rule_ep = FmBatchRenameRule {
        mode: "episode".into(),
        find: String::new(),
        replace: String::new(),
        use_regex: false,
        case_sensitive: false,
        include_ext: false,
        prefix: String::new(),
        suffix: String::new(),
        trim_start: 0,
        trim_end: 0,
        title: "葬送的芙莉莲".into(),
        season: Some(1),
        ep_offset: 0,
        ep_pad: 2,
        keep_tags: true,
        start_num: 1,
        step: 1,
        template: "{title} S{season}E{ep}{tags}{ext}".into(),
        template_tokens: Vec::new(),
        field_overrides: Default::default(),
    };
    let rows = compute_batch_rename_preview(&items, &rule_ep, &siblings).unwrap();
    assert_eq!(rows[0].new_name, "葬送的芙莉莲 S01E01 [1080p].mkv");
    assert_eq!(rows[1].new_name, "葬送的芙莉莲 S01E02 [1080p].mkv");
    assert!(rows.iter().all(|r| r.conflict.is_none() && r.changed));

    // 2. Duplicate target collision must be flagged
    let rule_dup = FmBatchRenameRule {
        mode: "sequence".into(),
        template: "SameName{ext}".into(),
        ..rule_ep.clone()
    };
    let dup_rows = compute_batch_rename_preview(&items, &rule_dup, &siblings).unwrap();
    assert!(dup_rows.iter().all(|r| r.conflict.is_some()));

    // 3. Regex find & replace
    let rule_re = FmBatchRenameRule {
        mode: "replace".into(),
        find: r"^\[LoliHouse\]\s*".into(),
        replace: "".into(),
        use_regex: true,
        ..rule_ep
    };
    let re_rows = compute_batch_rename_preview(&items, &rule_re, &siblings).unwrap();
    assert_eq!(re_rows[0].new_name, "葬送的芙莉莲 - 01 [1080p].mkv");
}

#[tokio::test]
async fn test_local_batch_rename_rolls_back_temp_files_on_phase_two_collision() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root).unwrap();

    let src_a = root.join("a.mkv");
    let existing_b = root.join("b.mkv");
    std::fs::write(&src_a, "FILE_A").unwrap();
    std::fs::write(&existing_b, "FILE_B").unwrap();

    let db = Database::open(&data_dir.join("rollback.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    // Phase 1 renames a.mkv -> .__sf_tmp_*, phase 2 collides with existing b.mkv and must roll back
    let res = execute_batch_rename(
        &coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![FmBatchRenamePreviewRow {
                id: src_a.to_string_lossy().to_string(),
                old_name: "a.mkv".into(),
                new_name: "b.mkv".into(),
                changed: true,
                conflict: None,
            }],
        },
    )
    .await
    .unwrap();

    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 1);
    assert!(
        src_a.exists(),
        "a.mkv must be rolled back to its original path"
    );
    assert_eq!(std::fs::read_to_string(&src_a).unwrap(), "FILE_A");
    assert_eq!(std::fs::read_to_string(&existing_b).unwrap(), "FILE_B");

    let leftover_tmps: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".__sf_tmp_"))
        .collect();
    assert!(
        leftover_tmps.is_empty(),
        "no .__sf_tmp_* temp files may remain after rollback, found: {:?}",
        leftover_tmps
    );
}

#[tokio::test]
async fn test_cached_episode_regex_case_insensitive_literal_and_async_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root).unwrap();

    let ep_sxe = root.join("Show.Name.S02E09.1080p.mkv");
    let ep_zh = root.join("测试番剧 第03集 [HEVC].mkv");
    let ep_lit = root.join("My.SHOW.Title.mkv");
    std::fs::write(&ep_sxe, "a").unwrap();
    std::fs::write(&ep_zh, "b").unwrap();
    std::fs::write(&ep_lit, "c").unwrap();

    let db = Database::open(&data_dir.join("preview.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-preview".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let items = vec![
        FmBatchRenameItemInput {
            id: ep_sxe.to_string_lossy().to_string(),
            name: "Show.Name.S02E09.1080p.mkv".into(),
            is_dir: false,
            parent_id: root.to_string_lossy().to_string(),
        },
        FmBatchRenameItemInput {
            id: ep_zh.to_string_lossy().to_string(),
            name: "测试番剧 第03集 [HEVC].mkv".into(),
            is_dir: false,
            parent_id: root.to_string_lossy().to_string(),
        },
    ];

    let ep_rule = FmBatchRenameRule {
        mode: "episode".into(),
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
        template: "{title} S{season}E{ep}{ext}".into(),
        template_tokens: Vec::new(),
        field_overrides: Default::default(),
    };
    let ep_rows = preview_batch_rename(
        &coord,
        &FmBatchRenamePreviewReq {
            medium: "local".into(),
            drive_id: String::new(),
            items,
            rule: ep_rule.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ep_rows[0].new_name, "Show.Name S02E09.mkv");
    assert_eq!(ep_rows[1].new_name, "测试番剧 S01E03.mkv");

    // Case-insensitive literal replacement with regex metacharacters in `find`.
    let lit_rule = FmBatchRenameRule {
        mode: "replace".into(),
        find: ".show.".into(),
        replace: "_Series_".into(),
        use_regex: false,
        case_sensitive: false,
        ..ep_rule
    };
    let lit_rows = preview_batch_rename(
        &coord,
        &FmBatchRenamePreviewReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![FmBatchRenameItemInput {
                id: ep_lit.to_string_lossy().to_string(),
                name: "My.SHOW.Title.mkv".into(),
                is_dir: false,
                parent_id: root.to_string_lossy().to_string(),
            }],
            rule: lit_rule.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(lit_rows[0].new_name, "My_Series_Title.mkv");
    assert!(lit_rows[0].changed);
    assert!(lit_rows[0].conflict.is_none());

    // Local preview enforces the 212-byte UTF-8 ceiling for two-phase temp renames
    let long_rule = FmBatchRenameRule {
        mode: "replace".into(),
        find: "My.SHOW.Title".into(),
        replace: format!("{}ab", "测".repeat(69)),
        use_regex: false,
        case_sensitive: true,
        ..lit_rule
    };
    let long_rows = preview_batch_rename(
        &coord,
        &FmBatchRenamePreviewReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![FmBatchRenameItemInput {
                id: ep_lit.to_string_lossy().to_string(),
                name: "My.SHOW.Title.mkv".into(),
                is_dir: false,
                parent_id: root.to_string_lossy().to_string(),
            }],
            rule: long_rule,
        },
    )
    .await
    .unwrap();
    assert_eq!(long_rows[0].new_name.len(), 213);
    assert!(long_rows[0]
        .conflict
        .as_deref()
        .is_some_and(|c| c.contains("212")));
}
