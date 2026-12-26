use super::super::types::CandidateGroup;
use crate::db::nodes::AncestorRow;
use crate::db::BlockingReadDb;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

fn lookup_cached_ancestor(
    id: &str,
    drive_id: &str,
    root_node: Option<&(String, String)>,
    dir_info: &HashMap<String, (String, String)>,
) -> Option<AncestorRow> {
    if id == drive_id {
        if let Some((parent_id, name)) = root_node {
            return Some((
                id.to_string(),
                drive_id.to_string(),
                parent_id.clone(),
                name.clone(),
                false,
            ));
        }
    } else if let Some((parent_id, name)) = dir_info.get(id) {
        return Some((
            id.to_string(),
            drive_id.to_string(),
            parent_id.clone(),
            name.clone(),
            false,
        ));
    }
    None
}

pub(in super::super) fn resolve_candidate_parent_paths(
    conn: &Connection,
    drive_id: &str,
    root_node: Option<&(String, String)>,
    dir_info: &HashMap<String, (String, String)>,
    candidates: &mut [CandidateGroup],
) -> Result<()> {
    if candidates.is_empty() {
        return Ok(());
    }
    let mut path_cache: HashMap<String, Option<String>> = HashMap::new();
    let mut ancestor_stmt: Option<rusqlite::CachedStatement<'_>> = None;
    let mut fetch_node = |id: &str| -> Result<Option<AncestorRow>> {
        if let Some(cached) = lookup_cached_ancestor(id, drive_id, root_node, dir_info) {
            return Ok(Some(cached));
        }

        let stmt = match ancestor_stmt.as_mut() {
            Some(stmt) => stmt,
            None => ancestor_stmt.insert(conn.prepare_cached(
                "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
            )?),
        };
        let row = stmt
            .query_row(params![id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                ))
            })
            .optional()?;
        Ok(row.filter(|(_, node_drive_id, _, _, _)| node_drive_id == drive_id))
    };

    for group in candidates {
        let resolved = BlockingReadDb::resolve_ancestor_path_cached(
            &group.parent_id,
            &mut path_cache,
            &mut fetch_node,
        )?;
        group.parent_path = resolved.unwrap_or_else(|| format!("/_unresolved/{}", group.parent_id));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_cached_ancestor_resolves_root_and_dir_entries() {
        let root = ("".to_string(), "DriveRoot".to_string());
        let mut dir_info = HashMap::new();
        dir_info.insert(
            "dir1".to_string(),
            ("drv1".to_string(), "Movies".to_string()),
        );

        assert_eq!(
            lookup_cached_ancestor("drv1", "drv1", Some(&root), &dir_info),
            Some((
                "drv1".to_string(),
                "drv1".to_string(),
                "".to_string(),
                "DriveRoot".to_string(),
                false,
            ))
        );
        assert_eq!(
            lookup_cached_ancestor("dir1", "drv1", Some(&root), &dir_info),
            Some((
                "dir1".to_string(),
                "drv1".to_string(),
                "drv1".to_string(),
                "Movies".to_string(),
                false,
            ))
        );
        assert_eq!(
            lookup_cached_ancestor("missing", "drv1", Some(&root), &dir_info),
            None
        );
        assert_eq!(
            lookup_cached_ancestor("drv1", "drv1", None, &dir_info),
            None
        );
    }

    #[test]
    fn resolve_candidate_parent_paths_handles_cache_db_fallback_cross_drive_and_unresolved() {
        use crate::db::test_helpers::{sample_drive, sample_node};
        use crate::db::Database;
        use tempfile::TempDir;

        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("parent_paths.db")).expect("open db");
        let drv1 = sample_drive("drv1", "DriveOne");
        let drv2 = sample_drive("drv2", "DriveTwo");
        db.blocking().upsert_drive(&drv1).expect("upsert drv1");
        db.blocking().upsert_drive(&drv2).expect("upsert drv2");

        db.blocking()
            .replace_drive_tree(
                &drv1,
                &[
                    sample_node("d_cached", "drv1", "drv1", "Cached", true),
                    sample_node("d_db_only", "drv1", "drv1", "DbOnly", true),
                ],
            )
            .expect("replace drv1");
        db.blocking()
            .replace_drive_tree(
                &drv2,
                &[sample_node("d_other", "drv2", "drv2", "Other", true)],
            )
            .expect("replace drv2");

        let conn = db.lock_writer_raw();
        let root = (String::new(), "DriveOne".to_string());
        let mut dir_info = HashMap::new();
        dir_info.insert(
            "d_cached".to_string(),
            ("drv1".to_string(), "Cached".to_string()),
        );

        let mut empty: Vec<CandidateGroup> = Vec::new();
        resolve_candidate_parent_paths(&conn, "drv1", Some(&root), &dir_info, &mut empty)
            .expect("empty candidates fast-path");

        let make_group = |parent_id: &str| CandidateGroup {
            parent_id: parent_id.to_string(),
            name: "dup.mkv".to_string(),
            is_dir: false,
            conflict_kind: "file_identical",
            prio: 3,
            count: 2,
            parent_path: String::new(),
            members: Vec::new(),
        };

        let mut candidates = vec![
            make_group("d_cached"),
            make_group("d_db_only"),
            make_group("d_other"),
            make_group("d_missing"),
        ];
        resolve_candidate_parent_paths(&conn, "drv1", Some(&root), &dir_info, &mut candidates)
            .expect("resolve candidate parent paths");

        assert_eq!(candidates[0].parent_path, "/DriveOne/Cached");
        assert_eq!(candidates[1].parent_path, "/DriveOne/DbOnly");
        assert_eq!(candidates[2].parent_path, "/_unresolved/d_other");
        assert_eq!(candidates[3].parent_path, "/_unresolved/d_missing");
    }
}
