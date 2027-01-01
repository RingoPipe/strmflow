use crate::models::{MetaDownloadSource, PendingOversizedMetaItem, SyncTask};
use std::collections::HashMap;

pub(super) const MAX_OVERSIZED_META_ITEMS: usize = 200;

pub(super) fn filter_and_cap_approval_items(
    items: Vec<PendingOversizedMetaItem>,
    ignored: &HashMap<String, i64>,
) -> Vec<PendingOversizedMetaItem> {
    let mut filtered: Vec<PendingOversizedMetaItem> = items
        .into_iter()
        .filter(|item| ignored.get(&item.item_key).copied() != Some(item.file_size))
        .collect();
    filtered.sort_by(|a, b| {
        b.file_size
            .cmp(&a.file_size)
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });
    filtered.truncate(MAX_OVERSIZED_META_ITEMS);
    filtered
}

pub(super) fn summarize_approval_budget(
    items: &[PendingOversizedMetaItem],
    fallback_limit_mb: u64,
) -> (i64, u64) {
    let total_bytes: i64 = items
        .iter()
        .fold(0i64, |acc, i| acc.saturating_add(i.file_size.max(0)));
    let limit_mb = items.first().map_or(fallback_limit_mb, |i| i.limit_mb);
    (total_bytes, limit_mb)
}

pub(super) fn should_use_local_mount(task: &SyncTask) -> bool {
    task.meta_download_source == MetaDownloadSource::LocalMount
        && !task.local_mount_root.trim().is_empty()
}
