use super::super::SyncCoordinator;
use crate::db::Database;
use crate::models::{CloudNode, SyncTask, TaskFolderMapping};
use crate::path_confinement::join_rel_path;
use crate::strm::safe_join_under_root_async;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

impl SyncCoordinator {
    pub fn resolve_mapping_strm_root(base_strm_dir: &Path, strm_sub_dir: &str) -> PathBuf {
        let sub = strm_sub_dir.trim();
        if sub.is_empty() {
            return base_strm_dir.to_path_buf();
        }
        let sub_path = Path::new(sub);
        if sub_path.is_absolute() || crate::path_utils::is_absolute_path_str(sub) {
            return sub_path.to_path_buf();
        }
        Self::join_rel(base_strm_dir, sub).unwrap_or_else(|e| {
            tracing::warn!(
                sub = %sub,
                error = %e,
                "Unsafe strm_sub_dir rejected; falling back to base_strm_dir"
            );
            base_strm_dir.to_path_buf()
        })
    }

    pub(in crate::engine) async fn resolve_mapping_strm_root_async(
        base_strm_dir: &Path,
        strm_sub_dir: &str,
    ) -> PathBuf {
        let sub = strm_sub_dir.trim();
        if sub.is_empty() {
            return base_strm_dir.to_path_buf();
        }
        let sub_path = Path::new(sub);
        if sub_path.is_absolute() || crate::path_utils::is_absolute_path_str(sub) {
            return sub_path.to_path_buf();
        }
        Self::join_rel_async(base_strm_dir.to_path_buf(), sub.to_string())
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(
                    sub = %sub,
                    error = %e,
                    "Unsafe strm_sub_dir rejected; falling back to base_strm_dir"
                );
                base_strm_dir.to_path_buf()
            })
    }

    pub fn resolve_mapping_mount_root(
        task: &SyncTask,
        drive_name: &str,
        mapping: &TaskFolderMapping,
    ) -> String {
        if !mapping.local_mount_path.trim().is_empty() {
            return mapping.local_mount_path.trim().to_string();
        }
        if task.folder_mappings.is_empty() || task.local_mount_root.trim().is_empty() {
            return task.local_mount_root.trim().to_string();
        }
        let prefix = Self::normalize_monitor_prefix(drive_name, &mapping.cloud_path);
        let drive_root = format!("/{}", drive_name);
        let rel_under_drive = if prefix == drive_root {
            ""
        } else if let Some(rest) = prefix.strip_prefix(&format!("{}/", drive_root)) {
            rest
        } else {
            prefix.trim_matches('/')
        };
        if rel_under_drive.is_empty() {
            task.local_mount_root.trim().to_string()
        } else {
            let base = task.local_mount_root.trim().trim_end_matches(['/', '\\']);
            if base.contains('\\') {
                format!("{}\\{}", base, rel_under_drive.replace('/', "\\"))
            } else {
                format!("{}/{}", base, rel_under_drive)
            }
        }
    }

    pub fn normalize_monitor_prefix(drive_name: &str, raw_monitor_path: &str) -> String {
        let clean = raw_monitor_path.trim().replace('\\', "/");
        let trimmed = clean.trim_matches('/');
        if trimmed.is_empty() {
            return format!("/{}", drive_name);
        }
        if trimmed == drive_name || trimmed.starts_with(&format!("{}/", drive_name)) {
            format!("/{}", trimmed)
        } else {
            format!("/{}/{}", drive_name, trimmed)
        }
    }

    pub fn strip_monitor_scope(full_cloud_path: &str, monitor_prefix: &str) -> Option<String> {
        let p = full_cloud_path.trim_end_matches('/');
        let m = monitor_prefix.trim_end_matches('/');
        if p == m {
            return Some(String::new());
        }
        let with_slash = format!("{}/", m);
        if p.starts_with(&with_slash) {
            return Some(p[with_slash.len()..].to_string());
        }
        None
    }

    pub(in crate::engine) fn join_rel(base: &Path, rel: &str) -> Result<PathBuf> {
        join_rel_path(base, rel)
    }

    pub(in crate::engine) async fn join_rel_async(base: PathBuf, rel: String) -> Result<PathBuf> {
        safe_join_under_root_async(base, rel).await
    }

    pub(in crate::engine) fn resolve_path_in_map(
        nodes: &HashMap<String, CloudNode>,
        start_id: &str,
    ) -> (String, usize) {
        let mut segs: Vec<String> = Vec::new();
        let mut cur = start_id.to_string();
        let mut seen: HashSet<String> = HashSet::new();
        for _ in 0..64 {
            if cur.is_empty() || !seen.insert(cur.clone()) {
                break;
            }
            if let Some(node) = nodes.get(&cur) {
                if !node.name.is_empty() {
                    segs.push(Database::sanitize_drive_segment(&node.name));
                }
                if node.parent_id.is_empty() || node.id == node.parent_id {
                    break;
                }
                cur = node.parent_id.clone();
            } else {
                break;
            }
        }
        segs.reverse();
        let depth = segs.len();
        let path = if segs.is_empty() {
            format!("/_unresolved/{}", start_id)
        } else {
            format!("/{}", segs.join("/"))
        };
        (path, depth)
    }

    pub(in crate::engine) fn resolve_path_cached(
        nodes: &HashMap<String, CloudNode>,
        cache: &mut HashMap<String, (String, usize)>,
        start_id: &str,
    ) -> (String, usize) {
        if let Some(hit) = cache.get(start_id) {
            return hit.clone();
        }
        let mut chain: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut cur = start_id;
        let mut base: Option<(String, usize)> = None;
        let mut hit_cycle_or_limit = false;
        let mut reached_end = false;

        for _ in 0..64 {
            if cur.is_empty() {
                reached_end = true;
                break;
            }
            if !seen.insert(cur) {
                hit_cycle_or_limit = true;
                break;
            }
            if let Some(cached) = cache.get(cur) {
                base = Some(cached.clone());
                reached_end = true;
                break;
            }
            if let Some(node) = nodes.get(cur) {
                chain.push(cur);
                if node.parent_id.is_empty() || node.id == node.parent_id {
                    reached_end = true;
                    break;
                }
                cur = node.parent_id.as_str();
            } else {
                reached_end = true;
                break;
            }
        }

        if !reached_end && !cur.is_empty() && nodes.contains_key(cur) {
            hit_cycle_or_limit = true;
        }

        if hit_cycle_or_limit || base.as_ref().map_or(0, |b| b.1) + chain.len() > 64 {
            return Self::resolve_path_in_map(nodes, start_id);
        }

        let (mut cur_path, mut cur_depth) = match base {
            Some((p, d)) if d > 0 => (p, d),
            _ => (String::new(), 0usize),
        };

        for &nid in chain.iter().rev() {
            let node = &nodes[nid];
            if !node.name.is_empty() {
                let seg = Database::sanitize_drive_segment(&node.name);
                if cur_depth == 0 {
                    cur_path = format!("/{}", seg);
                } else {
                    cur_path = format!("{}/{}", cur_path, seg);
                }
                cur_depth += 1;
            }
            let entry = if cur_depth == 0 {
                (format!("/_unresolved/{}", nid), 0)
            } else {
                (cur_path.clone(), cur_depth)
            };
            cache.insert(nid.to_string(), entry);
        }

        if let Some(hit) = cache.get(start_id) {
            hit.clone()
        } else {
            let res = (format!("/_unresolved/{}", start_id), 0);
            cache.insert(start_id.to_string(), res.clone());
            res
        }
    }

    pub(in crate::engine) fn resolve_node_path_with_dir_cache(
        nodes: &HashMap<String, CloudNode>,
        dir_cache: &mut HashMap<String, (String, usize)>,
        node: &CloudNode,
    ) -> (String, usize) {
        if node.is_dir {
            return Self::resolve_path_cached(nodes, dir_cache, &node.id);
        }
        if node.parent_id.is_empty() || node.id == node.parent_id {
            if node.name.is_empty() {
                return (format!("/_unresolved/{}", node.id), 0);
            }
            return (
                format!("/{}", Database::sanitize_drive_segment(&node.name)),
                1,
            );
        }
        let (ppath, pdepth) = Self::resolve_path_cached(nodes, dir_cache, &node.parent_id);
        if pdepth >= 64 {
            return Self::resolve_path_in_map(nodes, &node.id);
        }
        if node.name.is_empty() {
            return if pdepth == 0 {
                (format!("/_unresolved/{}", node.id), 0)
            } else {
                (ppath, pdepth)
            };
        }
        let seg = Database::sanitize_drive_segment(&node.name);
        if pdepth == 0 {
            (format!("/{}", seg), 1)
        } else {
            (format!("{}/{}", ppath, seg), pdepth + 1)
        }
    }
}
