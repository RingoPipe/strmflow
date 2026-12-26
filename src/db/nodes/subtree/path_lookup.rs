use super::helpers::{
    find_folder_child_with_sanitize_fallback, node_name_matches_segment,
    segment_needs_sanitize_fallback_with_mode, FIND_FOLDER_CHILD_EXACT_SQL,
};
use crate::db::BlockingReadDb;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;

impl BlockingReadDb {
    pub fn find_folder_id_by_path(
        &self,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        self.find_folder_id_by_path_with_mode(drive_id, cloud_path, cfg!(windows))
    }

    pub(crate) fn find_folder_id_by_path_with_mode(
        &self,
        drive_id: &str,
        cloud_path: &str,
        windows_fallback: bool,
    ) -> Result<Option<String>> {
        if drive_id.is_empty() {
            return Ok(None);
        }
        let trimmed = cloud_path.trim().trim_matches('/');
        if trimmed.is_empty() {
            return Ok(Some(drive_id.to_string()));
        }
        let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
        let conn = self.read_conn()?;
        let Some(root_node) = Self::get_node_on_conn(&conn, drive_id)? else {
            return Ok(None);
        };
        let mut idx = 0;
        if !segments.is_empty()
            && node_name_matches_segment(&root_node.name, segments[0], windows_fallback)
        {
            idx = 1;
        }
        let mut cur_id = drive_id.to_string();
        for seg in &segments[idx..] {
            let exact: Option<String> = conn
                .prepare_cached(FIND_FOLDER_CHILD_EXACT_SQL)?
                .query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                .optional()?;
            let next: Option<String> = if exact.is_some() {
                exact
            } else if segment_needs_sanitize_fallback_with_mode(seg, windows_fallback) {
                find_folder_child_with_sanitize_fallback(
                    &conn,
                    drive_id,
                    &cur_id,
                    seg,
                    windows_fallback,
                )?
            } else {
                None
            };
            match next {
                Some(nid) => cur_id = nid,
                None => return Ok(None),
            }
        }
        Ok(Some(cur_id))
    }

    pub fn find_folder_ids_by_paths(
        &self,
        drive_id: &str,
        cloud_paths: &[String],
    ) -> Result<HashMap<String, Option<String>>> {
        self.find_folder_ids_by_paths_with_mode(drive_id, cloud_paths, cfg!(windows))
    }

    pub(crate) fn find_folder_ids_by_paths_with_mode(
        &self,
        drive_id: &str,
        cloud_paths: &[String],
        windows_fallback: bool,
    ) -> Result<HashMap<String, Option<String>>> {
        let mut out: HashMap<String, Option<String>> = HashMap::with_capacity(cloud_paths.len());
        if cloud_paths.is_empty() {
            return Ok(out);
        }
        if drive_id.is_empty() {
            for cloud_path in cloud_paths {
                out.insert(cloud_path.clone(), None);
            }
            return Ok(out);
        }

        let mut non_empty_paths: Vec<&String> = Vec::with_capacity(cloud_paths.len());
        for cloud_path in cloud_paths {
            if out.contains_key(cloud_path) {
                continue;
            }
            if cloud_path.trim().trim_matches('/').is_empty() {
                out.insert(cloud_path.clone(), Some(drive_id.to_string()));
            } else {
                non_empty_paths.push(cloud_path);
            }
        }
        if non_empty_paths.is_empty() {
            return Ok(out);
        }

        let conn = self.read_conn()?;
        let Some(root_node) = Self::get_node_on_conn(&conn, drive_id)? else {
            for cloud_path in non_empty_paths {
                out.insert(cloud_path.clone(), None);
            }
            return Ok(out);
        };

        let mut exact_stmt = conn.prepare_cached(FIND_FOLDER_CHILD_EXACT_SQL)?;
        let mut child_cache: HashMap<(String, String), Option<String>> = HashMap::new();

        for cloud_path in non_empty_paths {
            if out.contains_key(cloud_path) {
                continue;
            }
            let trimmed = cloud_path.trim().trim_matches('/');
            let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
            let idx = usize::from(
                !segments.is_empty()
                    && node_name_matches_segment(&root_node.name, segments[0], windows_fallback),
            );
            let mut cur_id = drive_id.to_string();
            let mut found = true;
            for seg in &segments[idx..] {
                let key = (cur_id.clone(), (*seg).to_string());
                let next = if let Some(cached) = child_cache.get(&key) {
                    cached.clone()
                } else {
                    let exact: Option<String> = exact_stmt
                        .query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                        .optional()?;
                    let queried: Option<String> = if exact.is_some() {
                        exact
                    } else if segment_needs_sanitize_fallback_with_mode(seg, windows_fallback) {
                        find_folder_child_with_sanitize_fallback(
                            &conn,
                            drive_id,
                            &cur_id,
                            seg,
                            windows_fallback,
                        )?
                    } else {
                        None
                    };
                    child_cache.insert(key, queried.clone());
                    queried
                };
                match next {
                    Some(nid) => cur_id = nid,
                    None => {
                        found = false;
                        break;
                    }
                }
            }
            out.insert(cloud_path.clone(), if found { Some(cur_id) } else { None });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::db::test_helpers::{sample_drive, sample_node};
    use crate::db::Database;
    use tempfile::TempDir;

    #[test]
    fn find_folder_id_by_path_handles_empty_drive_and_non_windows_sanitize_fallback() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("path_lookup_harden.db")).expect("open db");
        let drive = sample_drive("drv_pl", "LookupDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");
        db.blocking()
            .replace_drive_tree(
                &drive,
                &[
                    sample_node("d_bs", "drv_pl", "drv_pl", r"A\B", true),
                    sample_node("d_dot", "drv_pl", "d_bs", "..", true),
                    sample_node("d_slash", "drv_pl", "drv_pl", "X/Y", true),
                ],
            )
            .expect("replace drive tree");

        let read = db.blocking();
        assert_eq!(
            read.find_folder_id_by_path_with_mode("", "/LookupDrive", false)
                .expect("empty drive single"),
            None
        );
        let empty_drive_batch = read
            .find_folder_ids_by_paths_with_mode("", &["/".to_string(), "/A".to_string()], false)
            .expect("empty drive batch");
        assert_eq!(empty_drive_batch.get("/"), Some(&None));
        assert_eq!(empty_drive_batch.get("/A"), Some(&None));

        // Sanitized backslash (\u{FF3C}), dot (\u{FF0E}), and slash (\u{FF0F}) must resolve on non-Windows too.
        let sanitized_path = "/LookupDrive/A\u{FF3C}B/\u{FF0E}\u{FF0E}";
        let slash_path = "/LookupDrive/X\u{FF0F}Y";
        assert_eq!(
            read.find_folder_id_by_path_with_mode("drv_pl", sanitized_path, false)
                .expect("single sanitized lookup"),
            Some("d_dot".to_string())
        );
        assert_eq!(
            read.find_folder_id_by_path_with_mode("drv_pl", slash_path, false)
                .expect("single slash lookup"),
            Some("d_slash".to_string())
        );

        let batch = read
            .find_folder_ids_by_paths_with_mode(
                "drv_pl",
                &[sanitized_path.to_string(), slash_path.to_string()],
                false,
            )
            .expect("batch sanitized lookup");
        assert_eq!(batch.get(sanitized_path), Some(&Some("d_dot".to_string())));
        assert_eq!(batch.get(slash_path), Some(&Some("d_slash".to_string())));
    }
}
