use crate::models::PendingApprovalBatch;
use std::collections::HashSet;

pub(super) fn append_unique_paths(
    target: &mut Vec<String>,
    seen: &mut HashSet<String>,
    paths: &[String],
) {
    for p in paths {
        if seen.insert(p.clone()) {
            target.push(p.clone());
        }
    }
}

#[derive(Default)]
pub(super) struct MergedDeletePaths {
    seen_strms: HashSet<String>,
    merged_strms: Vec<String>,
    seen_dirs: HashSet<String>,
    merged_dirs: Vec<String>,
    seen_metas: HashSet<String>,
    merged_metas: Vec<String>,
}

impl MergedDeletePaths {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn push_batch(&mut self, batch: &PendingApprovalBatch) {
        append_unique_paths(
            &mut self.merged_strms,
            &mut self.seen_strms,
            &batch.delete_strm_paths,
        );
        append_unique_paths(
            &mut self.merged_dirs,
            &mut self.seen_dirs,
            &batch.delete_folder_paths,
        );
        append_unique_paths(
            &mut self.merged_metas,
            &mut self.seen_metas,
            &batch.delete_meta_paths,
        );
    }

    pub(super) fn into_parts(self) -> (Vec<String>, Vec<String>, Vec<String>) {
        (self.merged_strms, self.merged_dirs, self.merged_metas)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ApprovalBatchKind;
    use chrono::Utc;

    #[test]
    fn append_unique_paths_preserves_order_and_deduplicates() {
        let mut target = Vec::new();
        let mut seen = HashSet::new();
        append_unique_paths(
            &mut target,
            &mut seen,
            &["/a.strm".into(), "/b.strm".into(), "/a.strm".into()],
        );
        append_unique_paths(
            &mut target,
            &mut seen,
            &["/b.strm".into(), "/c.strm".into()],
        );
        assert_eq!(target, vec!["/a.strm", "/b.strm", "/c.strm"]);
    }

    #[test]
    fn merged_delete_paths_accumulates_all_categories_without_duplicates() {
        let mut first = PendingApprovalBatch {
            id: "b1".to_string(),
            task_id: "t1".to_string(),
            task_name: "Task".to_string(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            created_at: Utc::now(),
            reason: "reason".to_string(),
            breaker_meta: None,
            delete_strm_paths: vec!["/a.strm".into(), "/b.strm".into()],
            delete_folder_paths: vec!["/dir1".into()],
            delete_meta_paths: vec!["/a.nfo".into()],
            oversized_meta_items: Vec::new(),
            media_migration_items: Vec::new(),
        };
        let second = PendingApprovalBatch {
            delete_strm_paths: vec!["/b.strm".into(), "/c.strm".into()],
            delete_folder_paths: vec!["/dir1".into(), "/dir2".into()],
            delete_meta_paths: vec!["/a.nfo".into(), "/b.nfo".into()],
            ..first.clone()
        };
        first.id = "b0".to_string();

        let mut acc = MergedDeletePaths::new();
        acc.push_batch(&first);
        acc.push_batch(&second);
        let (strms, dirs, metas) = acc.into_parts();
        assert_eq!(strms, vec!["/a.strm", "/b.strm", "/c.strm"]);
        assert_eq!(dirs, vec!["/dir1", "/dir2"]);
        assert_eq!(metas, vec!["/a.nfo", "/b.nfo"]);
    }
}
