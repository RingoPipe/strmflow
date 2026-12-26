mod browse;
mod defaults;
mod rename;
mod sync;
mod transfer;

#[cfg(test)]
mod serde_tests;

pub use browse::*;
pub use rename::*;
pub use sync::*;
pub use transfer::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_browse_types_serde_defaults() {
        let medium: FmStorageMedium = serde_json::from_value(serde_json::json!({
            "id": "m1",
            "medium": "local",
            "group": "local",
            "label": "Movies",
            "subtitle": "/Media/Movies",
            "root_path": "/Media/Movies",
            "drive_id": "",
            "read_only": false,
            "removable": true
        }))
        .unwrap();
        assert!(medium.exists);
        assert_eq!(medium.account_name, "");
        assert_eq!(medium.pool_size, 0);
        assert_eq!(medium.pool_projects, 0);

        let search: FmSearchQuery = serde_json::from_value(serde_json::json!({
            "medium": "local",
            "q": "dune"
        }))
        .unwrap();
        assert_eq!(search.kind, "all");
        assert_eq!(search.limit, 200);
        assert_eq!(search.drive_id, "");
        assert_eq!(search.root_path, "");
    }

    #[test]
    fn test_rename_and_transfer_types_serde_defaults() {
        let rule: FmBatchRenameRule = serde_json::from_value(serde_json::json!({
            "mode": "sequence"
        }))
        .unwrap();
        assert_eq!(rule.ep_pad, 2);
        assert_eq!(rule.start_num, 1);
        assert_eq!(rule.step, 1);
        assert_eq!(rule.template, "{title} {num}{ext}");
        assert!(!rule.use_regex);
        assert!(!rule.include_ext);

        let archive: FmDownloadArchiveReq = serde_json::from_value(serde_json::json!({
            "medium": "local",
            "item_ids": ["/Media/a.mkv"]
        }))
        .unwrap();
        assert_eq!(archive.format, "zip");
        assert!(archive.archive_name.is_none());

        let resp = FmMoveApiResp {
            op: FmOpResult {
                succeeded: 1,
                failed: 0,
                messages: vec!["ok".into()],
                errors: vec![],
            },
            migration_summary: None,
        };
        let serialized = serde_json::to_value(&resp).unwrap();
        assert!(serialized.get("migration_summary").is_none());
        assert_eq!(serialized["succeeded"], 1);
    }

    #[test]
    fn test_sync_types_serde_defaults_and_aliases() {
        let sync_req: FmSyncSelectedReq = serde_json::from_value(serde_json::json!({
            "drive_id": "drv1",
            "item_ids": ["f1"],
            "force_overwrite": true
        }))
        .unwrap();
        assert_eq!(sync_req.force_overwrite_strm, Some(true));
        assert!(!sync_req.dry_run);
        assert!(!sync_req.notify_emby);
        assert!(!sync_req.notify_rclone);

        let org_req: FmLocalOrganizeReq = serde_json::from_value(serde_json::json!({
            "root_path": "/Media/STRM"
        }))
        .unwrap();
        assert!(org_req.dry_run);
        assert!(org_req.clean_empty_dirs);
        assert!(org_req.clean_orphan_metas);
        assert!(org_req.clean_zero_files);
    }
}
