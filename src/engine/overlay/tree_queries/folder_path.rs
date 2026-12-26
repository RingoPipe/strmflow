use super::super::StagedTreeOverlay;
use crate::db::{BlockingReadDb, Database};
use anyhow::Result;

fn segment_matches(node_name: &str, seg: &str, windows_fallback: bool) -> bool {
    if node_name == seg {
        return true;
    }
    let drive_sanitized = Database::sanitize_drive_segment(node_name);
    if drive_sanitized == seg {
        return true;
    }
    windows_fallback && crate::path_utils::sanitize_windows_local_segment(&drive_sanitized) == seg
}

impl StagedTreeOverlay {
    fn find_matching_child_dir_in_overlay(
        &self,
        drive_id: &str,
        parent_id: &str,
        seg: &str,
        windows_fallback: bool,
    ) -> Option<String> {
        let child_ids = self
            .upserted_by_parent
            .get(&(drive_id.to_string(), parent_id.to_string()))?;
        for child_id in child_ids {
            if self.deleted_id_set.contains(child_id) {
                continue;
            }
            if let Some(ov) = self.upserted.get(child_id) {
                if ov.is_dir && !ov.trashed && segment_matches(&ov.name, seg, windows_fallback) {
                    return Some(ov.id.clone());
                }
            }
        }
        None
    }

    fn find_matching_child_dir_in_db(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        parent_id: &str,
        seg: &str,
        windows_fallback: bool,
    ) -> Result<Option<String>> {
        for db_child in db.list_direct_children_alive(drive_id, parent_id)? {
            if self.deleted_id_set.contains(&db_child.id) {
                continue;
            }
            if let Some(ov) = self.upserted.get(&db_child.id) {
                if ov.trashed || ov.parent_id != parent_id || !ov.is_dir {
                    continue;
                }
                if segment_matches(&ov.name, seg, windows_fallback) {
                    return Ok(Some(ov.id.clone()));
                }
            } else if db_child.is_dir && segment_matches(&db_child.name, seg, windows_fallback) {
                return Ok(Some(db_child.id));
            }
        }
        Ok(None)
    }

    pub(crate) fn find_folder_id_by_path(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        self.find_folder_id_by_path_with_mode(db, drive_id, cloud_path, cfg!(windows))
    }

    pub(crate) fn find_folder_id_by_path_with_mode(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        cloud_path: &str,
        windows_fallback: bool,
    ) -> Result<Option<String>> {
        let trimmed = cloud_path.trim().trim_matches('/');
        if trimmed.is_empty() {
            return Ok(Some(drive_id.to_string()));
        }
        let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
        let Some(root_node) = self.get_effective_node(db, drive_id)? else {
            return Ok(None);
        };
        let mut idx = 0;
        if !segments.is_empty() && segment_matches(&root_node.name, segments[0], windows_fallback) {
            idx = 1;
        }
        let mut cur_id = drive_id.to_string();
        for seg in &segments[idx..] {
            let found = match self.find_matching_child_dir_in_overlay(
                drive_id,
                &cur_id,
                seg,
                windows_fallback,
            ) {
                Some(id) => Some(id),
                None => self.find_matching_child_dir_in_db(
                    db,
                    drive_id,
                    &cur_id,
                    seg,
                    windows_fallback,
                )?,
            };
            match found {
                Some(nid) => cur_id = nid,
                None => return Ok(None),
            }
        }
        Ok(Some(cur_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CloudNode;

    fn make_node(id: &str, parent_id: &str, name: &str, is_dir: bool) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "drv1".to_string(),
            parent_id: parent_id.to_string(),
            name: name.to_string(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".to_string()
            } else {
                "video/x-matroska".to_string()
            },
            is_dir,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn find_folder_id_by_path_handles_empty_missing_root_and_file_vs_dir_collision() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("fp.db")).unwrap();
        let bdb = db.blocking();
        let mut ov = StagedTreeOverlay::default();

        // Empty or slash-only path resolves directly to drive_id
        assert_eq!(
            ov.find_folder_id_by_path_with_mode(&bdb, "drv1", "  /// ", false)
                .unwrap(),
            Some("drv1".to_string())
        );

        // Non-empty path returns None when drive root node is absent
        assert_eq!(
            ov.find_folder_id_by_path_with_mode(&bdb, "drv1", "/Root/Movies", false)
                .unwrap(),
            None
        );

        ov.upsert(make_node("drv1", "", "Root", true));
        ov.upsert(make_node("file_same", "drv1", "Movies", false));
        assert_eq!(
            ov.find_folder_id_by_path_with_mode(&bdb, "drv1", "/Root/Movies", false)
                .unwrap(),
            None
        );

        ov.upsert(make_node("dir_movies", "drv1", "Movies", true));
        assert_eq!(
            ov.find_folder_id_by_path_with_mode(&bdb, "drv1", "/Root/Movies", false)
                .unwrap(),
            Some("dir_movies".to_string())
        );
        // Works without leading root segment too
        assert_eq!(
            ov.find_folder_id_by_path_with_mode(&bdb, "drv1", "Movies", false)
                .unwrap(),
            Some("dir_movies".to_string())
        );

        ov.mark_deleted_dir("dir_movies".to_string());
        assert_eq!(
            ov.find_folder_id_by_path_with_mode(&bdb, "drv1", "/Root/Movies", false)
                .unwrap(),
            None
        );
    }
}
