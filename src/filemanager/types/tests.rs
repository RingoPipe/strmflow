use super::*;
use crate::engine::media_migrate::FmMoveMigrationSummary;
use serde_json::json;

#[test]
fn test_browse_types_serde_defaults_and_roundtrip() {
    let medium: FmStorageMedium = serde_json::from_value(json!({
        "id": "m1",
        "medium": "local",
        "group": "local",
        "label": "Media",
        "subtitle": "/media",
        "root_path": "/media",
        "drive_id": "",
        "read_only": false,
        "removable": true
    }))
    .unwrap();
    assert!(medium.exists);
    assert!(medium.account_name.is_empty());
    assert!(medium.account_email.is_empty());
    assert!(medium.pool_name.is_empty());
    assert_eq!(medium.pool_size, 0);
    assert_eq!(medium.pool_projects, 0);
    assert!(medium.read_stream_summary.is_empty());
    assert!(medium.write_stream_summary.is_empty());

    let encoded = serde_json::to_value(&medium).unwrap();
    let decoded: FmStorageMedium = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded.id, "m1");
    assert!(decoded.exists);

    let list_q: FmListQuery = serde_json::from_value(json!({ "medium": "local" })).unwrap();
    assert!(list_q.drive_id.is_empty());
    assert!(list_q.path.is_empty());
    assert!(list_q.folder_id.is_empty());
    assert!(!list_q.live);

    let search_q: FmSearchQuery = serde_json::from_value(json!({
        "medium": "gdrive",
        "q": "frieren"
    }))
    .unwrap();
    assert_eq!(search_q.kind, "all");
    assert_eq!(search_q.limit, 200);
    assert!(search_q.drive_id.is_empty());
    assert!(search_q.root_path.is_empty());

    let list_resp = FmListResp {
        medium: "gdrive".into(),
        drive_id: "drv1".into(),
        current_id: "root".into(),
        current_path: "/".into(),
        source: "tree".into(),
        read_only: false,
        account_name: "acc".into(),
        account_email: "acc@example.com".into(),
        pool_name: "pool".into(),
        pool_size: 2,
        pool_projects: 1,
        read_stream_summary: "4".into(),
        write_stream_summary: "2".into(),
        breadcrumbs: vec![FmBreadcrumb {
            id: "root".into(),
            name: "Root".into(),
            path: "/".into(),
        }],
        entries: vec![FmEntry {
            id: "e1".into(),
            name: "ep01.strm".into(),
            path: "/ep01.strm".into(),
            parent_id: "root".into(),
            is_dir: false,
            size: 128,
            modified_time: 1_700_000_000,
            ext: ".strm".into(),
            media_kind: "strm".into(),
            strm_target: Some("https://example.com/1".into()),
        }],
    };
    let roundtrip: FmListResp =
        serde_json::from_value(serde_json::to_value(&list_resp).unwrap()).unwrap();
    assert_eq!(roundtrip.entries.len(), 1);
    assert_eq!(
        roundtrip.entries[0].strm_target.as_deref(),
        Some("https://example.com/1")
    );
    assert_eq!(roundtrip.breadcrumbs[0].name, "Root");
}

#[test]
fn test_rename_types_serde_defaults_and_roundtrip() {
    let tok: FmRenameTemplateToken = serde_json::from_value(json!({
        "kind": "field",
        "value": "title"
    }))
    .unwrap();
    assert!(tok.prefix.is_empty());
    assert!(tok.suffix.is_empty());
    assert!(!tok.optional);

    let tok_rt: FmRenameTemplateToken =
        serde_json::from_value(serde_json::to_value(&tok).unwrap()).unwrap();
    assert_eq!(tok_rt.kind, "field");
    assert_eq!(tok_rt.value, "title");

    let rule: FmBatchRenameRule = serde_json::from_value(json!({
        "mode": "sequence"
    }))
    .unwrap();
    assert_eq!(rule.ep_pad, 2);
    assert_eq!(rule.start_num, 1);
    assert_eq!(rule.step, 1);
    assert_eq!(rule.template, "{title} {num}{ext}");
    assert!(!rule.use_regex);
    assert!(!rule.case_sensitive);
    assert!(!rule.include_ext);
    assert!(!rule.keep_tags);
    assert!(rule.season.is_none());
    assert!(rule.template_tokens.is_empty());
    assert!(rule.field_overrides.is_empty());

    let row = FmBatchRenamePreviewRow {
        id: "1".into(),
        old_name: "old.mkv".into(),
        new_name: "new.mkv".into(),
        changed: true,
        conflict: Some("duplicate".into()),
    };
    let row_rt: FmBatchRenamePreviewRow =
        serde_json::from_value(serde_json::to_value(&row).unwrap()).unwrap();
    assert_eq!(row_rt.new_name, "new.mkv");
    assert_eq!(row_rt.conflict.as_deref(), Some("duplicate"));
}

#[test]
fn test_sync_types_serde_defaults_and_force_overwrite_alias() {
    let req_alias: FmSyncSelectedReq = serde_json::from_value(json!({
        "drive_id": "drv1",
        "item_ids": ["n1"],
        "force_overwrite": true
    }))
    .unwrap();
    assert_eq!(req_alias.force_overwrite_strm, Some(true));
    assert!(!req_alias.dry_run);
    assert!(!req_alias.notify_emby);
    assert!(!req_alias.notify_rclone);
    assert!(req_alias.output_dir.is_empty());

    let req_canonical: FmSyncSelectedReq = serde_json::from_value(json!({
        "drive_id": "drv1",
        "item_ids": ["n1"],
        "force_overwrite_strm": false
    }))
    .unwrap();
    assert_eq!(req_canonical.force_overwrite_strm, Some(false));

    let organize: FmLocalOrganizeReq = serde_json::from_value(json!({
        "root_path": "/media"
    }))
    .unwrap();
    assert!(organize.dry_run);
    assert!(organize.clean_empty_dirs);
    assert!(organize.clean_orphan_metas);
    assert!(organize.clean_zero_files);
}

#[test]
fn test_transfer_types_serde_defaults_flatten_and_skip_none() {
    let archive: FmDownloadArchiveReq = serde_json::from_value(json!({
        "medium": "local",
        "item_ids": ["/media/a.mkv"]
    }))
    .unwrap();
    assert_eq!(archive.format, "zip");
    assert!(archive.archive_name.is_none());
    assert!(archive.drive_id.is_empty());

    let move_req: FmMoveApiReq = serde_json::from_value(json!({
        "src_medium": "gdrive",
        "src_drive_id": "drv_a",
        "item_ids": ["f1"],
        "dst_medium": "gdrive",
        "dst_drive_id": "drv_b",
        "dst_folder_id": "fld_b"
    }))
    .unwrap();
    assert_eq!(move_req.transfer.src_drive_id, "drv_a");
    assert_eq!(move_req.transfer.dst_drive_id, "drv_b");
    assert!(!move_req.transfer.delete_source);
    assert!(move_req.migration.is_none());

    let resp_without_migration = FmMoveApiResp {
        op: FmOpResult {
            succeeded: 1,
            failed: 0,
            messages: vec!["ok".into()],
            errors: Vec::new(),
        },
        migration_summary: None,
    };
    let val_none = serde_json::to_value(&resp_without_migration).unwrap();
    assert_eq!(val_none["succeeded"], 1);
    assert!(val_none.get("migration_summary").is_none());

    let resp_with_migration = FmMoveApiResp {
        op: resp_without_migration.op,
        migration_summary: Some(FmMoveMigrationSummary::default()),
    };
    let val_some = serde_json::to_value(&resp_with_migration).unwrap();
    assert!(val_some.get("migration_summary").is_some());
}

#[test]
fn test_types_serde_overrides_and_missing_required_fields() {
    // Explicit false/custom overrides must override defaults.
    let medium: FmStorageMedium = serde_json::from_value(json!({
        "id": "m2",
        "medium": "gdrive",
        "group": "gdrive",
        "label": "Team",
        "subtitle": "drv",
        "root_path": "/",
        "drive_id": "drv_1",
        "read_only": true,
        "removable": false,
        "exists": false,
        "pool_size": 3,
        "pool_projects": 2
    }))
    .unwrap();
    assert!(!medium.exists);
    assert_eq!(medium.pool_size, 3);
    assert_eq!(medium.pool_projects, 2);

    let organize: FmLocalOrganizeReq = serde_json::from_value(json!({
        "root_path": "/media",
        "dry_run": false,
        "clean_empty_dirs": false,
        "clean_orphan_metas": false,
        "clean_zero_files": false
    }))
    .unwrap();
    assert!(!organize.dry_run);
    assert!(!organize.clean_empty_dirs);
    assert!(!organize.clean_orphan_metas);
    assert!(!organize.clean_zero_files);

    let rule: FmBatchRenameRule = serde_json::from_value(json!({
        "mode": "episode",
        "ep_pad": 4,
        "start_num": 10,
        "step": 2,
        "template": "{title}-{ep}{ext}",
        "use_regex": true,
        "case_sensitive": true,
        "include_ext": true,
        "keep_tags": true,
        "season": 3,
        "ep_offset": -1
    }))
    .unwrap();
    assert_eq!(rule.ep_pad, 4);
    assert_eq!(rule.start_num, 10);
    assert_eq!(rule.step, 2);
    assert_eq!(rule.template, "{title}-{ep}{ext}");
    assert_eq!(rule.season, Some(3));
    assert_eq!(rule.ep_offset, -1);

    let search_q: FmSearchQuery = serde_json::from_value(json!({
        "medium": "local",
        "q": "test",
        "kind": "video",
        "limit": 50
    }))
    .unwrap();
    assert_eq!(search_q.kind, "video");
    assert_eq!(search_q.limit, 50);

    // Remaining request/response types deserialize defaults and serialize cleanly.
    let mkdir_req: FmMkdirReq = serde_json::from_value(json!({
        "medium": "local",
        "name": "Season 1"
    }))
    .unwrap();
    assert!(mkdir_req.drive_id.is_empty());
    assert!(mkdir_req.parent_path.is_empty());
    assert!(mkdir_req.parent_id.is_empty());
    assert_eq!(mkdir_req.name, "Season 1");

    let rename_req: FmRenameReq = serde_json::from_value(json!({
        "medium": "gdrive",
        "item_id": "n1",
        "new_name": "renamed.mkv"
    }))
    .unwrap();
    assert!(rename_req.drive_id.is_empty());
    assert_eq!(rename_req.item_id, "n1");

    let del_req: FmDeleteReq = serde_json::from_value(json!({
        "medium": "local",
        "item_ids": ["/media/a.mkv"]
    }))
    .unwrap();
    assert!(del_req.drive_id.is_empty());
    assert_eq!(del_req.item_ids.len(), 1);

    let batch_input: FmBatchRenameItemInput = serde_json::from_value(json!({
        "id": "i1",
        "name": "ep01.mkv"
    }))
    .unwrap();
    assert!(!batch_input.is_dir);
    assert!(batch_input.parent_id.is_empty());

    let compare_req: FmCompareStrmReq = serde_json::from_value(json!({
        "drive_id": "drv1"
    }))
    .unwrap();
    assert!(compare_req.folder_id.is_empty());
    assert!(compare_req.task_id.is_empty());
    assert!(compare_req.local_strm_dir.is_empty());

    let notify_req: FmNotifyRefreshReq = serde_json::from_value(json!({
        "medium": "local",
        "paths": ["/media/a"]
    }))
    .unwrap();
    assert!(!notify_req.refresh_rclone);
    assert!(!notify_req.refresh_emby);

    let search_resp = FmSearchResp {
        medium: "local".into(),
        query: "ep".into(),
        truncated: true,
        entries: Vec::new(),
    };
    let search_rt: FmSearchResp =
        serde_json::from_value(serde_json::to_value(&search_resp).unwrap()).unwrap();
    assert!(search_rt.truncated);
    assert_eq!(search_rt.query, "ep");

    let archive_resp = FmDownloadArchivePrepareResp {
        token: "tok".into(),
        download_url: "/api/fm/archive/tok".into(),
        filename: "pack.zip".into(),
        format: "zip".into(),
        file_count: 2,
        total_bytes: 1024,
    };
    let archive_json = serde_json::to_value(&archive_resp).unwrap();
    assert_eq!(archive_json["file_count"], 2);
    assert_eq!(archive_json["total_bytes"], 1024);

    // Missing required fields must fail deserialization cleanly.
    assert!(serde_json::from_value::<FmRenameReq>(json!({ "medium": "local" })).is_err());
    assert!(serde_json::from_value::<FmMkdirReq>(json!({ "medium": "local" })).is_err());
    assert!(serde_json::from_value::<FmDeleteReq>(json!({ "medium": "local" })).is_err());
    assert!(serde_json::from_value::<FmTransferReq>(json!({ "src_medium": "local" })).is_err());
    assert!(serde_json::from_value::<FmBatchRenameRule>(json!({})).is_err());
    assert!(serde_json::from_value::<FmAddRootReq>(json!({ "name": "Media" })).is_err());
    assert!(serde_json::from_value::<FmInitRootReq>(json!({})).is_err());
    assert!(serde_json::from_value::<FmLocalOrganizeReq>(json!({})).is_err());
}
