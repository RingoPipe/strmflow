use crate::engine::incremental::{Pass3ResolvedBatch, StagedChange};
use crate::engine::overlay::{ResolvedCloudChange, StagedTreeOverlay};
use crate::engine::SyncCoordinator;
use crate::path_utils::AncestorPrefixSet;
use anyhow::Result;
use std::collections::HashMap;

fn partition_deleted_changes(
    overlay: &mut StagedTreeOverlay,
    mut staged_deleted: Vec<StagedChange>,
) -> (Vec<StagedChange>, Vec<String>) {
    staged_deleted.sort_by(|a, b| {
        let la = a.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
        let lb = b.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
        la.cmp(&lb)
    });

    let mut deleted_dir_ancestors = AncestorPrefixSet::new();
    let mut kept_deleted = Vec::with_capacity(staged_deleted.len());
    let mut deleted_dir_ids_to_count: Vec<String> = Vec::new();
    for sc in staged_deleted {
        let Some(ref op) = sc.old_path else {
            // Created & trashed within one debounce window (never existed in tree) -> clean no-op
            continue;
        };
        if deleted_dir_ancestors.has_strict_ancestor(op) {
            continue;
        }
        if sc.is_dir {
            deleted_dir_ids_to_count.push(sc.entry.file_id.clone());
            overlay.mark_deleted_dir(sc.entry.file_id.clone());
            deleted_dir_ancestors.insert(op);
        } else {
            overlay.mark_deleted_file(sc.entry.file_id.clone());
        }
        kept_deleted.push(sc);
    }
    (kept_deleted, deleted_dir_ids_to_count)
}

pub(in crate::engine::incremental) async fn resolve_staged_changes_pass3(
    coord: &SyncCoordinator,
    drive_id: &str,
    base_token: &str,
    overlay: &mut StagedTreeOverlay,
    staged_alive: Vec<StagedChange>,
    staged_deleted: Vec<StagedChange>,
    initial_node_ids: &[Option<String>],
) -> Result<Option<Pass3ResolvedBatch>> {
    let (kept_deleted, deleted_dir_ids_to_count) =
        partition_deleted_changes(overlay, staged_deleted);

    let drive_id_owned = drive_id.to_string();
    let base_token_owned = base_token.to_string();
    let node_ids_owned = initial_node_ids.to_vec();
    let mut overlay_moved = std::mem::take(overlay);
    let (ov_back, cas_ok, final_paths, deleted_subtree_counts) = coord
        .db
        .run_blocking(move |bdb| {
            let cur_token = bdb
                .get_drive(&drive_id_owned)?
                .map(|d| d.start_page_token)
                .unwrap_or_default();
            if cur_token != base_token_owned {
                return Ok((overlay_moved, false, Vec::new(), HashMap::new()));
            }
            let final_paths =
                overlay_moved.resolve_node_paths_batch_cached(&bdb, &node_ids_owned)?;
            let mut counts = HashMap::with_capacity(deleted_dir_ids_to_count.len());
            for fid in deleted_dir_ids_to_count {
                let c = bdb.count_subtree_files(&fid).unwrap_or(0);
                counts.insert(fid, c);
            }
            Ok((overlay_moved, true, final_paths, counts))
        })
        .await?;
    *overlay = ov_back;
    if !cas_ok {
        return Ok(None);
    }

    let mut orphan_alive_count = 0usize;
    let mut resolved_changes = Vec::with_capacity(staged_alive.len() + kept_deleted.len());
    for (sc, new_path) in staged_alive.into_iter().zip(final_paths) {
        if new_path.is_none() && sc.entry.node.is_some() {
            orphan_alive_count += 1;
        }
        resolved_changes.push(ResolvedCloudChange {
            file_id: sc.entry.file_id,
            is_dir: sc.is_dir,
            old_path: sc.old_path,
            new_path,
            old_parent_id: sc.old_parent_id,
            old_name: sc.old_name,
            old_md5: sc.old_md5,
            old_size: sc.old_size,
            new_node: sc.entry.node,
            deleted_subtree_files: 0,
        });
    }
    for sc in kept_deleted {
        let deleted_subtree_files = if sc.is_dir {
            deleted_subtree_counts
                .get(&sc.entry.file_id)
                .copied()
                .unwrap_or(0)
        } else {
            0
        };
        resolved_changes.push(ResolvedCloudChange {
            file_id: sc.entry.file_id,
            is_dir: sc.is_dir,
            old_path: sc.old_path,
            new_path: None,
            old_parent_id: sc.old_parent_id,
            old_name: sc.old_name,
            old_md5: sc.old_md5,
            old_size: sc.old_size,
            new_node: None,
            deleted_subtree_files,
        });
    }
    Ok(Some(Pass3ResolvedBatch {
        resolved_changes,
        orphan_alive_count,
    }))
}
