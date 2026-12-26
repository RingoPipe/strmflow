use super::types::RawScannedEntry;
use crate::engine::SyncCoordinator;
use crate::models::{CloudNode, DriveRecord, SyncTask};
use crate::path_utils::norm_slash_path;
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(in crate::media_catalog) fn group_bulk_subtree_into_raw_entries(
    root_id: &str,
    all_nodes: Vec<(CloudNode, String)>,
) -> Vec<RawScannedEntry> {
    let mut parent_by_id: HashMap<String, String> = HashMap::with_capacity(all_nodes.len());
    let mut top_shows: HashMap<String, CloudNode> = HashMap::new();
    for (node, _) in &all_nodes {
        parent_by_id.insert(node.id.clone(), node.parent_id.clone());
        if node.parent_id == root_id && node.is_dir && !node.trashed {
            top_shows.insert(node.id.clone(), node.clone());
        }
    }
    if top_shows.is_empty() {
        return Vec::new();
    }

    let mut direct_children_by_show: HashMap<String, Vec<CloudNode>> =
        HashMap::with_capacity(top_shows.len());
    let mut subtree_files_by_show: HashMap<String, Vec<(CloudNode, String)>> =
        HashMap::with_capacity(top_shows.len());

    let resolve_top_show = |start_parent: &str| -> Option<String> {
        let mut cur = start_parent;
        for _ in 0..32 {
            if top_shows.contains_key(cur) {
                return Some(cur.to_string());
            }
            if cur == root_id {
                return None;
            }
            match parent_by_id.get(cur) {
                Some(p) if p != cur => cur = p.as_str(),
                _ => return None,
            }
        }
        None
    };

    for (node, full_rel) in all_nodes {
        if node.trashed || node.parent_id == root_id {
            continue;
        }
        if top_shows.contains_key(&node.parent_id) {
            direct_children_by_show
                .entry(node.parent_id.clone())
                .or_default()
                .push(node.clone());
        }
        if !node.is_dir {
            if let Some(show_id) = resolve_top_show(&node.parent_id) {
                let rel_under_entry = full_rel
                    .split_once('/')
                    .map(|(_, rest)| rest.to_string())
                    .unwrap_or_else(|| node.name.clone());
                subtree_files_by_show
                    .entry(show_id)
                    .or_default()
                    .push((node, rel_under_entry));
            }
        }
    }

    let mut entries = Vec::with_capacity(top_shows.len());
    for (show_id, show_node) in top_shows {
        let direct = direct_children_by_show.remove(&show_id).unwrap_or_default();
        let files = subtree_files_by_show.remove(&show_id).unwrap_or_default();
        entries.push((show_node, direct, files));
    }
    entries
}

pub(in crate::media_catalog) fn resolve_task_root_cloud_and_local(
    drive: &DriveRecord,
    task: &SyncTask,
) -> Option<(String, PathBuf)> {
    let monitor = norm_slash_path(&task.cloud_monitor_path);
    let local_root = task.strm_output_dir.trim();
    if !monitor.is_empty() && !local_root.is_empty() {
        return Some((monitor, PathBuf::from(local_root)));
    }
    for m in &task.folder_mappings {
        let cp = norm_slash_path(&m.cloud_path);
        let sub = m.strm_sub_dir.trim();
        if !cp.is_empty() {
            if !local_root.is_empty() {
                return Some((
                    cp,
                    SyncCoordinator::resolve_mapping_strm_root(Path::new(local_root), sub),
                ));
            }
            if !sub.is_empty()
                && (Path::new(sub).is_absolute() || crate::path_utils::is_absolute_path_str(sub))
            {
                return Some((cp, PathBuf::from(sub)));
            }
        }
    }
    let fallback = format!("/{}", drive.drive_name.trim_matches('/'));
    if !local_root.is_empty() {
        Some((fallback, PathBuf::from(local_root)))
    } else {
        None
    }
}

fn is_node_under_root(
    db: &crate::db::BlockingReadDb,
    drive_id: &str,
    root_id: &str,
    child: &CloudNode,
) -> Result<bool> {
    let mut cur_parent = child.parent_id.clone();
    for _ in 0..32 {
        if cur_parent == root_id {
            return Ok(true);
        }
        if cur_parent.is_empty() || cur_parent == drive_id {
            return Ok(false);
        }
        let Some(parent_node) = db.get_node(&cur_parent)? else {
            return Ok(false);
        };
        if parent_node.drive_id != drive_id
            || parent_node.trashed
            || parent_node.parent_id == cur_parent
        {
            return Ok(false);
        }
        cur_parent = parent_node.parent_id;
    }
    Ok(false)
}

pub(super) async fn load_raw_entries(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    root_cloud_path: &str,
    only_folder_id: Option<&str>,
) -> Result<Vec<RawScannedEntry>> {
    let drive_id = drive.drive_id.clone();
    let drive_name = drive.drive_name.clone();
    let root_cp_clone = root_cloud_path.to_string();
    let only_fid = only_folder_id.map(str::to_string);

    coord
        .db
        .run_blocking(move |db| {
            let root_id = if root_cp_clone == "/"
                || root_cp_clone.eq_ignore_ascii_case(&format!("/{}", drive_name))
            {
                drive_id.clone()
            } else {
                match db.find_folder_id_by_path(&drive_id, &root_cp_clone)? {
                    Some(id) => id,
                    None => return Ok(Vec::new()),
                }
            };
            if let Some(ref want) = only_fid {
                let Some(child) = db.get_node(want)? else {
                    return Ok(Vec::new());
                };
                if !child.is_dir
                    || child.trashed
                    || child.drive_id != drive_id
                    || !is_node_under_root(&db, &drive_id, &root_id, &child)?
                {
                    return Ok(Vec::new());
                }
                let direct_children = db.list_children(&drive_id, &child.id)?;
                let subtree_files = db.list_subtree_files_with_rel_path(&drive_id, &child.id)?;
                return Ok(vec![(child, direct_children, subtree_files)]);
            }
            let all_nodes = db.list_subtree_files_with_rel_path(&drive_id, &root_id)?;
            Ok(group_bulk_subtree_into_raw_entries(&root_id, all_nodes))
        })
        .await
}
