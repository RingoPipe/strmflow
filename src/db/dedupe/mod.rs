mod classify;
mod queries;
mod types;

use super::{BlockingReadDb, Database};
use crate::models::DriveDuplicatesSummary;
use anyhow::Result;
use classify::{
    assemble_duplicate_groups, classify_duplicate_groups, compute_empty_dirs,
    prune_candidate_groups,
};
use queries::{
    count_standalone_zero_byte_files, load_duplicate_members_by_ids,
    resolve_candidate_parent_paths, scan_drive_active_index,
};
use types::{ReadSnapshotGuard, MAX_RETURNED_GROUPS};

impl BlockingReadDb {
    pub fn inspect_duplicate_siblings_summary(
        &self,
        drive_id: &str,
        account_read_only: bool,
    ) -> Result<DriveDuplicatesSummary> {
        let conn = self.read_conn()?;
        let tx_guard = ReadSnapshotGuard::begin(&conn)?;

        let standalone_zero_byte_files = count_standalone_zero_byte_files(&conn, drive_id)?;
        let scan = scan_drive_active_index(&conn, drive_id)?;
        let empty_dirs = compute_empty_dirs(&scan.dir_info, &scan.file_bearing_parents);
        let grouped = load_duplicate_members_by_ids(&conn, &scan.duplicate_ids)?;

        let mut summary = DriveDuplicatesSummary {
            account_read_only,
            standalone_zero_byte_files,
            empty_dirs,
            ..Default::default()
        };

        let mut candidates = classify_duplicate_groups(grouped, &mut summary);
        prune_candidate_groups(&mut candidates);
        resolve_candidate_parent_paths(
            &conn,
            drive_id,
            scan.root_node.as_ref(),
            &scan.dir_info,
            &mut candidates,
        )?;
        tx_guard.commit()?;

        candidates.sort_by(|a, b| {
            a.prio
                .cmp(&b.prio)
                .then_with(|| b.count.cmp(&a.count))
                .then_with(|| a.parent_path.cmp(&b.parent_path))
                .then_with(|| a.name.cmp(&b.name))
        });
        if candidates.len() > MAX_RETURNED_GROUPS {
            candidates.truncate(MAX_RETURNED_GROUPS);
        }

        summary.groups = assemble_duplicate_groups(drive_id, candidates, &scan.direct_child_counts);
        Ok(summary)
    }
}

#[allow(dead_code)]
impl Database {
    #[allow(dead_code)]
    pub async fn inspect_duplicate_siblings_summary(
        &self,
        drive_id: &str,
        account_read_only: bool,
    ) -> Result<DriveDuplicatesSummary> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| {
            db.inspect_duplicate_siblings_summary(&drive_id, account_read_only)
        })
        .await
    }
}
