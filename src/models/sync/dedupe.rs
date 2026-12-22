use super::drive::CloudNode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateNodeBrief {
    pub id: String,
    pub size: i64,
    pub md5_checksum: String,
    pub modified_time: i64,
    pub mime_type: String,
    pub child_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateSiblingGroup {
    pub drive_id: String,
    pub parent_id: String,
    pub parent_path: String,
    pub name: String,
    pub is_dir: bool,
    pub count: usize,
    pub node_ids: Vec<String>,
    /// "dir_duplicate" | "file_identical" | "file_size_mismatch" | "file_has_zero_byte"
    #[serde(default)]
    pub conflict_kind: String,
    #[serde(default)]
    pub nodes: Vec<DuplicateNodeBrief>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DriveDuplicatesSummary {
    pub groups: Vec<DuplicateSiblingGroup>,
    pub total_duplicate_groups: usize,
    pub duplicate_dir_groups: usize,
    pub duplicate_file_identical_groups: usize,
    pub duplicate_file_mismatch_groups: usize,
    pub duplicate_file_zero_groups: usize,
    pub standalone_zero_byte_files: usize,
    pub empty_dirs: usize,
    pub account_read_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeMismatchPolicy {
    #[default]
    KeepLargest,
    KeepNewestValid,
    SmartByType,
    RenameKeepAll,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveDedupeOptions {
    #[serde(default = "crate::models::default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub path_prefix: String,
    #[serde(default = "crate::models::default_true")]
    pub merge_duplicate_dirs: bool,
    #[serde(default = "crate::models::default_true")]
    pub dedupe_identical_files: bool,
    #[serde(default)]
    pub size_mismatch_policy: SizeMismatchPolicy,
    #[serde(default = "crate::models::default_true")]
    pub clean_zero_byte_files: bool,
    #[serde(default = "crate::models::default_true")]
    pub clean_empty_dirs: bool,
    /// Optional explicit pool ID for writable accounts; empty = auto-use drive's pool writable accounts or primary account.
    #[serde(default)]
    pub write_pool_id: String,
    /// Write streams for file-level dedupe/trash/rename (0 = auto-adaptive by writable carrier, >0 = manual streams).
    #[serde(default)]
    pub concurrency: usize,
    /// Allow exceeding the empirically recommended write stream cap (e.g. >6 single / >12 pool, hard cap 8/16).
    #[serde(default)]
    pub allow_over_cap: bool,
}

impl Default for DriveDedupeOptions {
    fn default() -> Self {
        Self {
            dry_run: true,
            path_prefix: String::new(),
            merge_duplicate_dirs: true,
            dedupe_identical_files: true,
            size_mismatch_policy: SizeMismatchPolicy::KeepLargest,
            clean_zero_byte_files: true,
            clean_empty_dirs: true,
            write_pool_id: String::new(),
            concurrency: 0,
            allow_over_cap: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DedupeActionItem {
    /// "merge_dir" | "move_child" | "trash_dup_dir" | "trash_identical_file" | "trash_smaller_file" | "trash_zero_file" | "rename_conflict_file" | "trash_empty_dir" | "skip_mismatch"
    pub kind: String,
    pub path: String,
    pub node_id: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DriveDedupeReport {
    pub drive_id: String,
    pub drive_name: String,
    pub dry_run: bool,
    pub duration_ms: u128,
    pub dirs_merged: usize,
    pub children_moved: usize,
    pub duplicate_dirs_trashed: usize,
    pub identical_files_trashed: usize,
    pub mismatch_files_trashed: usize,
    pub mismatch_files_renamed: usize,
    pub mismatch_groups_skipped: usize,
    pub zero_byte_files_trashed: usize,
    pub empty_dirs_trashed: usize,
    pub remaining_duplicate_groups: usize,
    pub actions: Vec<DedupeActionItem>,
    pub errors: Vec<String>,
}

pub fn is_truly_zero_byte_file(node: &CloudNode) -> bool {
    !node.is_dir
        && node.size == 0
        && !node.mime_type.starts_with("application/vnd.google-apps.")
        && node.shortcut_target_id.is_empty()
}
