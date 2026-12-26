use crate::metadata_transfer::MetaDownloadItem;
use crate::models::DownstreamChangeEvent;
use crate::path_utils::PathLookupSet;

pub(super) fn dedup_download_items(items: Vec<MetaDownloadItem>) -> Vec<(usize, MetaDownloadItem)> {
    let mut seen_dsts = PathLookupSet::new();
    items
        .into_iter()
        .enumerate()
        .filter(|(_, item)| seen_dsts.insert(&item.dst))
        .collect()
}

pub(super) fn build_download_event(item: &MetaDownloadItem) -> DownstreamChangeEvent {
    DownstreamChangeEvent {
        action: if item.is_overwrite {
            "update_meta".into()
        } else {
            "create".into()
        },
        media_kind: "metadata".into(),
        is_dir: false,
        cloud_rel_path: item.full_cp.clone(),
        local_path: item.dst.to_string_lossy().into_owned(),
        file_size: item.node.size,
    }
}
