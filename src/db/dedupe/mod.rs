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
                .then_with(|| a.parent_id.cmp(&b.parent_id))
        });
        if candidates.len() > MAX_RETURNED_GROUPS {
            candidates.truncate(MAX_RETURNED_GROUPS);
        }

        summary.groups = assemble_duplicate_groups(drive_id, candidates, &scan.direct_child_counts);
        Ok(summary)
    }
}

impl Database {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::{sample_drive, sample_node};
    use tempfile::TempDir;

    #[tokio::test]
    async fn inspect_duplicate_siblings_summary_async_handles_empty_and_populated_drives() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("dedupe_mod.db")).expect("open db");

        let empty_summary = db
            .inspect_duplicate_siblings_summary("missing_drive", true)
            .await
            .expect("empty drive summary");
        assert!(empty_summary.account_read_only);
        assert_eq!(empty_summary.total_duplicate_groups, 0);
        assert_eq!(empty_summary.empty_dirs, 0);
        assert_eq!(empty_summary.standalone_zero_byte_files, 0);
        assert!(empty_summary.groups.is_empty());

        let drive = sample_drive("drv_async_dup", "AsyncDup");
        db.blocking().upsert_drive(&drive).expect("upsert drive");

        let mut zero_file =
            sample_node("f_zero", "drv_async_dup", "d_root_sub", "empty.mkv", false);
        zero_file.size = 0;

        let mut dup_a = sample_node("f_dup_a", "drv_async_dup", "d_root_sub", "dup.mkv", false);
        dup_a.size = 2048;
        dup_a.md5_checksum = "aaa".to_string();
        let mut dup_b = sample_node("f_dup_b", "drv_async_dup", "d_root_sub", "dup.mkv", false);
        dup_b.size = 2048;
        dup_b.md5_checksum = "aaa".to_string();

        db.blocking()
            .replace_drive_tree(
                &drive,
                &[
                    sample_node(
                        "d_root_sub",
                        "drv_async_dup",
                        "drv_async_dup",
                        "Media",
                        true,
                    ),
                    sample_node(
                        "d_empty",
                        "drv_async_dup",
                        "drv_async_dup",
                        "EmptyDir",
                        true,
                    ),
                    zero_file,
                    dup_a,
                    dup_b,
                ],
            )
            .expect("replace drive tree");

        let summary = db
            .inspect_duplicate_siblings_summary("drv_async_dup", false)
            .await
            .expect("populated drive summary");
        assert!(!summary.account_read_only);
        assert_eq!(summary.total_duplicate_groups, 1);
        assert_eq!(summary.duplicate_file_identical_groups, 1);
        assert_eq!(summary.standalone_zero_byte_files, 1);
        assert_eq!(summary.empty_dirs, 1);
        assert_eq!(summary.groups.len(), 1);
        assert_eq!(summary.groups[0].parent_path, "/AsyncDup/Media");
        assert_eq!(summary.groups[0].conflict_kind, "file_identical");
    }

    #[test]
    fn inspect_duplicate_siblings_summary_orders_same_parent_path_deterministically() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("dedupe_tiebreak.db")).expect("open db");
        let drive = sample_drive("drv_tie", "TieDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");

        // Two duplicate parent folders share the exact same resolved path "/TieDrive/Movies".
        let nodes = vec![
            sample_node("d_parent_b", "drv_tie", "drv_tie", "Movies", true),
            sample_node("d_parent_a", "drv_tie", "drv_tie", "Movies", true),
            sample_node("f_b1", "drv_tie", "d_parent_b", "ep.mkv", false),
            sample_node("f_b2", "drv_tie", "d_parent_b", "ep.mkv", false),
            sample_node("f_a1", "drv_tie", "d_parent_a", "ep.mkv", false),
            sample_node("f_a2", "drv_tie", "d_parent_a", "ep.mkv", false),
        ];
        db.blocking()
            .replace_drive_tree(&drive, &nodes)
            .expect("replace drive tree");

        let summary = db
            .blocking()
            .inspect_duplicate_siblings_summary("drv_tie", false)
            .expect("summary");
        let file_groups: Vec<&str> = summary
            .groups
            .iter()
            .filter(|g| !g.is_dir)
            .map(|g| g.parent_id.as_str())
            .collect();
        assert_eq!(file_groups, vec!["d_parent_a", "d_parent_b"]);
    }
}
