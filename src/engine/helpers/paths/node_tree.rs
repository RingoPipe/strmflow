use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::CloudNode;
use std::collections::{HashMap, HashSet};

impl SyncCoordinator {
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

#[cfg(test)]
mod tests {
    use super::*;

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
            size: if is_dir { 0 } else { 1024 },
            md5_checksum: String::new(),
            modified_time: 0,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn resolve_node_path_with_dir_cache_handles_orphan_empty_name_and_self_parent() {
        let mut nodes = HashMap::new();
        let root = make_node("drv1", "", "Root", true);
        let sub = make_node("d1", "drv1", "Movies", true);
        nodes.insert(root.id.clone(), root);
        nodes.insert(sub.id.clone(), sub);
        let mut cache = HashMap::new();

        let self_parent_unnamed = make_node("f_self_empty", "f_self_empty", "", false);
        assert_eq!(
            SyncCoordinator::resolve_node_path_with_dir_cache(
                &nodes,
                &mut cache,
                &self_parent_unnamed
            ),
            ("/_unresolved/f_self_empty".to_string(), 0)
        );

        let root_file = make_node("f_root", "", "a/b.mkv", false);
        assert_eq!(
            SyncCoordinator::resolve_node_path_with_dir_cache(&nodes, &mut cache, &root_file),
            ("/a／b.mkv".to_string(), 1)
        );

        let orphan_file = make_node("f_orphan", "missing_dir", "ep1.mkv", false);
        assert_eq!(
            SyncCoordinator::resolve_node_path_with_dir_cache(&nodes, &mut cache, &orphan_file),
            ("/ep1.mkv".to_string(), 1)
        );

        let orphan_unnamed = make_node("f_orphan_empty", "missing_dir", "", false);
        assert_eq!(
            SyncCoordinator::resolve_node_path_with_dir_cache(&nodes, &mut cache, &orphan_unnamed),
            ("/_unresolved/f_orphan_empty".to_string(), 0)
        );

        let unnamed_in_dir = make_node("f_unnamed_in_dir", "d1", "", false);
        assert_eq!(
            SyncCoordinator::resolve_node_path_with_dir_cache(&nodes, &mut cache, &unnamed_in_dir),
            ("/Root/Movies".to_string(), 2)
        );

        let normal = make_node("f_ok", "d1", "film.mkv", false);
        assert_eq!(
            SyncCoordinator::resolve_node_path_with_dir_cache(&nodes, &mut cache, &normal),
            ("/Root/Movies/film.mkv".to_string(), 3)
        );
    }
}
