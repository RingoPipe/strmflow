use crate::engine::SyncCoordinator;
use crate::filemanager::rename::classify_media_kind;
use crate::filemanager::types::{FmEntry, FmSearchQuery, FmSearchResp};
use anyhow::Result;

pub(in crate::filemanager::browse) async fn search_cloud_files(
    coord: &SyncCoordinator,
    q: &FmSearchQuery,
    kw: &str,
    limit: usize,
) -> Result<FmSearchResp> {
    let rows = coord
        .db
        .search_drive_nodes(q.drive_id.trim(), kw, q.kind.as_str(), limit + 1)
        .await?;
    let truncated = rows.len() > limit;
    let entries = rows
        .into_iter()
        .take(limit)
        .map(|(n, full_path)| {
            let (ext, media_kind) = classify_media_kind(&n.name, n.is_dir);
            FmEntry {
                id: n.id,
                name: n.name,
                path: full_path,
                parent_id: n.parent_id,
                is_dir: n.is_dir,
                size: n.size,
                modified_time: n.modified_time,
                ext,
                media_kind,
                strm_target: None,
            }
        })
        .collect();
    Ok(FmSearchResp {
        medium: "gdrive".into(),
        query: kw.to_string(),
        truncated,
        entries,
    })
}
