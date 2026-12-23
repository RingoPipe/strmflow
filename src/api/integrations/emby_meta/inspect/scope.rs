use crate::api::integrations::emby_path::ManualEmbyTaskBinding;
use crate::engine::SyncCoordinator;
use anyhow::Result;

fn parent_rel_path(rel: &str) -> Option<String> {
    let clean = rel.trim_matches(['/', '\\']);
    if clean.is_empty() {
        return None;
    }
    match clean.rsplit_once('/') {
        Some((parent, _)) => Some(parent.to_string()),
        None => Some(String::new()),
    }
}

pub(super) async fn resolve_cloud_folder_scope(
    coord: &SyncCoordinator,
    binding: &ManualEmbyTaskBinding,
) -> Result<Option<(String, String, String)>> {
    let direct_cloud = binding.cloud_path_for_rel(&binding.rel_path);
    if let Some(fid) = coord
        .db
        .find_folder_id_by_path(&binding.drive_id, &direct_cloud)
        .await?
    {
        return Ok(Some((fid, binding.rel_path.clone(), direct_cloud)));
    }
    if let Some(parent_rel) = parent_rel_path(&binding.rel_path) {
        let parent_cloud = binding.cloud_path_for_rel(&parent_rel);
        if let Some(fid) = coord
            .db
            .find_folder_id_by_path(&binding.drive_id, &parent_cloud)
            .await?
        {
            return Ok(Some((fid, parent_rel, parent_cloud)));
        }
    }
    Ok(None)
}
