use super::super::state::PreloadedSubtree;
use crate::db::BlockingReadDb;
use crate::engine::overlay::StagedTreeOverlay;
use crate::models::{DriveRecord, TaskFolderMapping};
use anyhow::{anyhow, Result};
use std::collections::HashMap;

pub(super) fn resolve_mapping_root_folder_id(
    db: &BlockingReadDb,
    drive: &DriveRecord,
    m: &TaskFolderMapping,
    active_overlay: Option<&StagedTreeOverlay>,
) -> Result<String> {
    if !m.cloud_folder_id.trim().is_empty() {
        return Ok(m.cloud_folder_id.trim().to_string());
    }
    let found = if let Some(ov) = active_overlay {
        ov.find_folder_id_by_path(db, &drive.drive_id, &m.cloud_path)?
    } else {
        db.find_folder_id_by_path(&drive.drive_id, &m.cloud_path)?
    };
    found.ok_or_else(|| {
        anyhow!(
            "在网盘 '{}' 目录树中未找到路径 '{}'",
            drive.drive_name,
            m.cloud_path
        )
    })
}

pub(in super::super) fn populate_folder_id_cache(
    folder_id_cache: &mut HashMap<String, Option<String>>,
    mapping_cloud_path: &str,
    preloaded: &PreloadedSubtree,
) {
    folder_id_cache
        .entry(mapping_cloud_path.to_string())
        .or_insert_with(|| Some(preloaded.root_folder_id.clone()));
    let trimmed_root = mapping_cloud_path.trim_end_matches('/');
    for (node, rel_path) in &preloaded.items {
        if node.is_dir {
            let full_dir_cp = format!("{trimmed_root}/{rel_path}");
            // Keep the first ID for duplicate sibling directories to match SQLite LIMIT 1.
            folder_id_cache
                .entry(full_dir_cp)
                .or_insert_with(|| Some(node.id.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CloudNode;

    fn item(id: &str, name: &str, is_dir: bool) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "d1".to_string(),
            parent_id: "root".to_string(),
            name: name.to_string(),
            mime_type: String::new(),
            is_dir,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 0,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn populate_folder_id_cache_trims_slashes_and_keeps_first_duplicate_dir() {
        let preloaded = PreloadedSubtree {
            root_folder_id: "root-1".to_string(),
            items: vec![
                (item("dir-a", "Action", true), "Action".to_string()),
                (item("dir-b", "Action", true), "Action".to_string()),
                (item("file-1", "a.mkv", false), "Action/a.mkv".to_string()),
            ],
        };
        let mut cache = HashMap::new();
        populate_folder_id_cache(&mut cache, "/Drive/Movies///", &preloaded);

        assert_eq!(
            cache.get("/Drive/Movies///"),
            Some(&Some("root-1".to_string()))
        );
        assert_eq!(
            cache.get("/Drive/Movies/Action"),
            Some(&Some("dir-a".to_string()))
        );
        assert!(!cache.contains_key("/Drive/Movies/Action/a.mkv"));
    }
}
