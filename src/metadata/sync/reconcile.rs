use super::hash::compute_file_md5;
use super::truth_table::{evaluate_alive_metadata, AliveMetaDecision, AliveMetaInput};
use crate::models::SyncTask;
use std::path::Path;

/// Cloud metadata candidate inputs for lazy local reconciliation when the cloud file is alive.
#[derive(Debug, Clone, Copy)]
pub struct CloudAliveMetaInput<'a> {
    pub local_path: &'a Path,
    pub cloud_size: i64,
    pub cloud_md5: &'a str,
    pub cloud_mtime: i64,
    pub allowed_for_upload: bool,
}

/// Lazily evaluates the alive-metadata truth table for an existing cloud metadata node.
///
/// Uses a single `std::fs::metadata` lookup per candidate, checks `MetaConflictPolicy`,
/// upload permissions, and modification timestamps before comparing content, and skips
/// `compute_file_md5` when the policy always returns `NoOp` or when non-negative byte sizes differ.
pub fn evaluate_cloud_alive_metadata(
    task: &SyncTask,
    input: CloudAliveMetaInput<'_>,
) -> AliveMetaDecision {
    let md = match std::fs::metadata(input.local_path) {
        Ok(md) => md,
        Err(_) => {
            return evaluate_alive_metadata(
                task,
                AliveMetaInput {
                    cloud_exists: true,
                    local_exists: false,
                    same_content: false,
                    cloud_mtime: input.cloud_mtime,
                    local_mtime: 0,
                    cloud_explicitly_deleted_event: false,
                    allowed_for_upload: input.allowed_for_upload,
                },
            );
        }
    };

    let local_mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let diff_decision = evaluate_alive_metadata(
        task,
        AliveMetaInput {
            cloud_exists: true,
            local_exists: true,
            same_content: false,
            cloud_mtime: input.cloud_mtime,
            local_mtime,
            cloud_explicitly_deleted_event: false,
            allowed_for_upload: input.allowed_for_upload,
        },
    );
    if diff_decision == AliveMetaDecision::NoOp {
        return AliveMetaDecision::NoOp;
    }

    let same_content = if !input.cloud_md5.is_empty() {
        if input.cloud_size >= 0 && md.len() != input.cloud_size as u64 {
            false
        } else {
            compute_file_md5(input.local_path)
                .map(|m| m.eq_ignore_ascii_case(input.cloud_md5))
                .unwrap_or(false)
        }
    } else {
        input.cloud_size >= 0 && md.len() == input.cloud_size as u64
    };

    if same_content {
        AliveMetaDecision::NoOp
    } else {
        diff_decision
    }
}
