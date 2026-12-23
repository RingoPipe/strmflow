use super::model::{path_in_scope, DedupeGraphState};
use crate::engine::SyncCoordinator;
use crate::models::DedupeActionItem;
use std::collections::HashMap;

const MAX_REPORT_ACTIONS: usize = 300;

impl DedupeGraphState {
    pub(in crate::engine::dedupe) fn push_action(
        &mut self,
        kind: &str,
        path: String,
        node_id: String,
        detail: String,
    ) {
        if self.report.actions.len() < MAX_REPORT_ACTIONS {
            self.report.actions.push(DedupeActionItem {
                kind: kind.to_string(),
                path,
                node_id,
                detail,
            });
        }
    }

    pub(in crate::engine::dedupe) fn count_remaining_duplicate_groups(&mut self) -> usize {
        let mut rem_groups: HashMap<(String, String, bool), usize> = HashMap::new();
        let Self {
            drive_id,
            scope_prefix,
            scope_child_prefix,
            nodes_map,
            path_cache,
            ..
        } = self;
        for n in nodes_map.values() {
            if n.id == *drive_id {
                continue;
            }
            let (npath, _) =
                SyncCoordinator::resolve_node_path_with_dir_cache(nodes_map, path_cache, n);
            if !path_in_scope(scope_prefix, scope_child_prefix, &npath) {
                continue;
            }
            *rem_groups
                .entry((n.parent_id.clone(), n.name.clone(), n.is_dir))
                .or_insert(0) += 1;
        }
        rem_groups.values().filter(|&&c| c > 1).count()
    }
}
