use super::helpers::{
    find_folder_child_with_windows_fallback, node_name_matches_segment,
    segment_needs_sanitize_fallback_with_mode, FIND_FOLDER_CHILD_EXACT_SQL,
    FIND_FOLDER_CHILD_WITH_SLASH_FALLBACK_SQL,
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
            let next: Option<String> = if windows_fallback {
                let exact: Option<String> = conn
                    .prepare_cached(FIND_FOLDER_CHILD_EXACT_SQL)?
                    .query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                    .optional()?;
                if exact.is_some() {
                    exact
                } else if segment_needs_sanitize_fallback_with_mode(seg, true) {
                    find_folder_child_with_windows_fallback(&conn, drive_id, &cur_id, seg)?
                } else {
                    None
                }
            } else {
                let sql = if seg.contains('\u{FF0F}') {
                    FIND_FOLDER_CHILD_WITH_SLASH_FALLBACK_SQL
                } else {
                    FIND_FOLDER_CHILD_EXACT_SQL
                };
                conn.prepare_cached(sql)?
                    .query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                    .optional()?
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
        let mut fallback_stmt: Option<rusqlite::CachedStatement<'_>> = None;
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
                    let queried: Option<String> = if windows_fallback {
                        let exact: Option<String> = exact_stmt
                            .query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                            .optional()?;
                        if exact.is_some() {
                            exact
                        } else if segment_needs_sanitize_fallback_with_mode(seg, true) {
                            find_folder_child_with_windows_fallback(&conn, drive_id, &cur_id, seg)?
                        } else {
                            None
                        }
                    } else if seg.contains('\u{FF0F}') {
                        let stmt = match fallback_stmt.as_mut() {
                            Some(s) => s,
                            None => fallback_stmt.insert(
                                conn.prepare_cached(FIND_FOLDER_CHILD_WITH_SLASH_FALLBACK_SQL)?,
                            ),
                        };
                        stmt.query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                            .optional()?
                    } else {
                        exact_stmt
                            .query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                            .optional()?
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
