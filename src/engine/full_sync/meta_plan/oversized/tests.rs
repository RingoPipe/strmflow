use super::budget::{
    filter_and_cap_approval_items, should_use_local_mount, summarize_approval_budget,
    MAX_OVERSIZED_META_ITEMS,
};
use super::format::{
    format_oversized_skip_sample_action, oversized_meta_source_label, resolve_oversized_item_key,
};
use super::record_oversized_meta_skip;
use crate::engine::full_sync::meta_plan::StageCloudMetaItemReq;
use crate::models::{
    CloudNode, MetaDownloadSource, PendingOversizedMetaItem, SyncExecutionStats, SyncTask,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;

fn sample_node(id: &str, size: i64) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: "drv-1".to_string(),
        parent_id: "parent-1".to_string(),
        name: "poster.jpg".to_string(),
        mime_type: "image/jpeg".to_string(),
        is_dir: false,
        size,
        md5_checksum: "abc".to_string(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

fn sample_pending_item(
    key: &str,
    rel_path: &str,
    size: i64,
    limit_mb: u64,
) -> PendingOversizedMetaItem {
    PendingOversizedMetaItem {
        item_key: key.to_string(),
        drive_id: "drv-1".to_string(),
        file_id: key.to_string(),
        rel_path: rel_path.to_string(),
        full_cloud_path: format!("/{}", rel_path),
        dst_path: format!("/strm/{}", rel_path),
        local_mount_root: String::new(),
        use_local_mount: false,
        file_size: size,
        limit_mb,
    }
}

#[test]
fn record_oversized_meta_skip_enqueues_approval_item_and_uses_rel_path_fallback_key() {
    let task = SyncTask {
        id: "task-1".to_string(),
        max_meta_size_mb: 10,
        oversized_meta_approval_enabled: true,
        meta_download_source: MetaDownloadSource::LocalMount,
        local_mount_root: "/mnt/cloud".to_string(),
        ..Default::default()
    };

    let node = sample_node("", 12 * 1024 * 1024);
    let upload_exts = HashSet::new();
    let req = StageCloudMetaItemReq {
        task: &task,
        node: &node,
        full_cp: "/Movies/poster.jpg",
        rel_path: "Movies/poster.jpg",
        strm_root: Path::new("/strm"),
        upload_exts: &upload_exts,
        planned_delete_files: &[],
        planned_delete_folders: &[],
        planned_delete_strms: &[],
        dry_run: false,
    };
    let mut stats = SyncExecutionStats::default();
    let mut pending = Vec::new();

    record_oversized_meta_skip(
        &req,
        Path::new("/strm/Movies/poster.jpg"),
        &mut stats,
        &mut pending,
    );

    assert_eq!(stats.meta_oversize_skipped, 1);
    assert_eq!(stats.oversized_meta_items.len(), 1);
    assert_eq!(stats.sample_actions.len(), 1);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].item_key, "Movies/poster.jpg");
    assert!(pending[0].use_local_mount);
}

#[test]
fn record_oversized_meta_skip_skips_pending_queue_on_dry_run() {
    let task = SyncTask {
        id: "task-2".to_string(),
        max_meta_size_mb: 5,
        oversized_meta_approval_enabled: true,
        ..Default::default()
    };

    let node = sample_node("file-123", 8 * 1024 * 1024);
    let upload_exts = HashSet::new();
    let req = StageCloudMetaItemReq {
        task: &task,
        node: &node,
        full_cp: "/Shows/fanart.jpg",
        rel_path: "Shows/fanart.jpg",
        strm_root: Path::new("/strm"),
        upload_exts: &upload_exts,
        planned_delete_files: &[],
        planned_delete_folders: &[],
        planned_delete_strms: &[],
        dry_run: true,
    };
    let mut stats = SyncExecutionStats::default();
    let mut pending = Vec::new();

    record_oversized_meta_skip(
        &req,
        Path::new("/strm/Shows/fanart.jpg"),
        &mut stats,
        &mut pending,
    );

    assert_eq!(stats.meta_oversize_skipped, 1);
    assert_eq!(stats.oversized_meta_items.len(), 1);
    assert!(pending.is_empty());
}

#[test]
fn filter_and_cap_approval_items_excludes_matching_ignored_sorts_and_caps() {
    let mut items = vec![
        sample_pending_item("ignored-same", "b.jpg", 500, 10),
        sample_pending_item("ignored-diff", "c.jpg", 600, 10),
        sample_pending_item("tie-b", "z.jpg", 800, 10),
        sample_pending_item("tie-a", "a.jpg", 800, 10),
    ];
    for idx in 0..(MAX_OVERSIZED_META_ITEMS + 5) {
        items.push(sample_pending_item(
            &format!("extra-{idx}"),
            &format!("extra/{idx:03}.jpg"),
            100,
            10,
        ));
    }
    let mut ignored = HashMap::new();
    ignored.insert("ignored-same".to_string(), 500);
    ignored.insert("ignored-diff".to_string(), 599);

    let filtered = filter_and_cap_approval_items(items, &ignored);

    assert_eq!(filtered.len(), MAX_OVERSIZED_META_ITEMS);
    assert_eq!(filtered[0].item_key, "tie-a");
    assert_eq!(filtered[1].item_key, "tie-b");
    assert_eq!(filtered[2].item_key, "ignored-diff");
    assert!(!filtered.iter().any(|item| item.item_key == "ignored-same"));
}

#[test]
fn summarize_approval_budget_clamps_negative_sizes_and_uses_fallback_limit() {
    let empty = summarize_approval_budget(&[], 15);
    assert_eq!(empty, (0, 15));

    let items = vec![
        sample_pending_item("k1", "a.jpg", -100, 20),
        sample_pending_item("k2", "b.jpg", 4096, 30),
    ];
    assert_eq!(summarize_approval_budget(&items, 15), (4096, 20));

    let extreme = vec![
        sample_pending_item("big1", "a.jpg", i64::MAX, 20),
        sample_pending_item("big2", "b.jpg", 1024, 20),
    ];
    assert_eq!(summarize_approval_budget(&extreme, 15), (i64::MAX, 20));
}

#[test]
fn should_use_local_mount_requires_local_mount_source_and_non_empty_root() {
    let mut task = SyncTask {
        meta_download_source: MetaDownloadSource::LocalMount,
        local_mount_root: "   ".to_string(),
        ..Default::default()
    };
    assert!(!should_use_local_mount(&task));

    task.local_mount_root = "/mnt/drive".to_string();
    assert!(should_use_local_mount(&task));

    task.meta_download_source = MetaDownloadSource::DriveApi;
    assert!(!should_use_local_mount(&task));
}

#[test]
fn formatting_helpers_preserve_labels_keys_and_sample_action_text() {
    assert_eq!(oversized_meta_source_label(true), "local_mount");
    assert_eq!(oversized_meta_source_label(false), "cloud");
    assert_eq!(resolve_oversized_item_key("id-1", "a/b.jpg"), "id-1");
    assert_eq!(resolve_oversized_item_key("", "a/b.jpg"), "a/b.jpg");
    assert_eq!(
        format_oversized_skip_sample_action("Movies/poster.jpg", 12 * 1024 * 1024, 10),
        "[跳过超大元数据] Movies/poster.jpg (12.0 MB > 10 MB)"
    );
}
