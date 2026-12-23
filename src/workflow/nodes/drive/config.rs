use crate::models::{DriveDedupeOptions, DuplicateStrmPolicy, SizeMismatchPolicy, SyncTriggerMode};
use anyhow::{bail, Result};
use serde_json::Value;

pub(super) fn require_non_empty_field<'a>(
    cfg: &'a Value,
    key: &str,
    empty_error: &str,
) -> Result<&'a str> {
    let value = cfg.get(key).and_then(|v| v.as_str()).unwrap_or("").trim();
    if value.is_empty() {
        bail!("{}", empty_error);
    }
    Ok(value)
}

pub(super) fn parse_dry_run(cfg: &Value) -> bool {
    cfg.get("dry_run")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub(super) fn parse_task_sync_mode(cfg: &Value) -> SyncTriggerMode {
    let mode_str = cfg
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("full_tree");
    match mode_str {
        "full_local" => SyncTriggerMode::FullLocal,
        "incremental_api" => SyncTriggerMode::IncrementalApi,
        _ => SyncTriggerMode::FullTree,
    }
}

pub(super) fn parse_duplicate_policy(cfg: &Value) -> DuplicateStrmPolicy {
    match cfg
        .get("duplicate_policy")
        .and_then(|v| v.as_str())
        .unwrap_or("skip")
    {
        "force_generate" => DuplicateStrmPolicy::ForceGenerate,
        _ => DuplicateStrmPolicy::Skip,
    }
}

pub(in crate::workflow::nodes) fn parse_dedupe_options(cfg: &Value) -> DriveDedupeOptions {
    let policy = match cfg
        .get("size_mismatch_policy")
        .and_then(|v| v.as_str())
        .unwrap_or("keep_largest")
    {
        "keep_newest_valid" => SizeMismatchPolicy::KeepNewestValid,
        "smart_by_type" => SizeMismatchPolicy::SmartByType,
        "rename_keep_all" => SizeMismatchPolicy::RenameKeepAll,
        "skip" => SizeMismatchPolicy::Skip,
        _ => SizeMismatchPolicy::KeepLargest,
    };
    DriveDedupeOptions {
        dry_run: cfg.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true),
        path_prefix: cfg
            .get("path_prefix")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        merge_duplicate_dirs: cfg
            .get("merge_duplicate_dirs")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        dedupe_identical_files: cfg
            .get("dedupe_identical_files")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        size_mismatch_policy: policy,
        clean_zero_byte_files: cfg
            .get("clean_zero_byte_files")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        clean_empty_dirs: cfg
            .get("clean_empty_dirs")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        write_pool_id: cfg
            .get("write_pool_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        concurrency: cfg.get("concurrency").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
        allow_over_cap: cfg
            .get("allow_over_cap")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    }
}
