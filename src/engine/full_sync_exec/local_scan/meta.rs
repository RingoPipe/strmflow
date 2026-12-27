use super::super::state::{FullLocalScanOutcome, LocalScanCtx};
use crate::engine::SyncCoordinator;
use crate::metadata::{evaluate_alive_metadata, AliveMetaDecision, AliveMetaInput};
use crate::models::{OversizedMetaSummary, PendingOversizedMetaItem};
use anyhow::Result;
use std::path::Path;

pub(super) fn reconcile_full_local_meta_file(
    ctx: &LocalScanCtx,
    rel_path: &str,
    entry: &walkdir::DirEntry,
    src_md: Option<&walkdir::Metadata>,
    fsize: i64,
    out: &mut FullLocalScanOutcome,
) -> Result<bool> {
    let dst_meta = match SyncCoordinator::join_rel(&ctx.m_strm_root, rel_path) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe metadata path in local full sync");
            out.errors.push(format!("{rel_path}: {e}"));
            return Ok(false);
        }
    };
    out.expected_meta_paths.insert(&dst_meta);
    let dst_md = std::fs::metadata(crate::path_utils::to_windows_io_path(&dst_meta)).ok();
    let dst_exists = dst_md.is_some();
    let same = dst_md
        .as_ref()
        .is_some_and(|md| i64::try_from(md.len()).unwrap_or(i64::MAX) == fsize);
    let src_mtime = src_md
        .and_then(|md| md.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let dst_mtime = dst_md
        .as_ref()
        .and_then(|md| md.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));

    let dec = evaluate_alive_metadata(
        &ctx.scoped_task,
        AliveMetaInput {
            cloud_exists: true,
            local_exists: dst_exists,
            same_content: same,
            cloud_mtime: src_mtime,
            local_mtime: dst_mtime,
            cloud_explicitly_deleted_event: false,
            allowed_for_upload: false,
        },
    );
    if matches!(
        dec,
        AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud
    ) {
        if let Some(max_bytes) = ctx.rules.max_meta_bytes {
            if fsize > max_bytes {
                record_oversized_local_meta(ctx, rel_path, fsize, &dst_meta, out);
                return Ok(false);
            }
        }
        if !ctx.dry_run {
            if let Err(err) = crate::path_utils::atomic_copy_file(
                entry.path(),
                &dst_meta,
                Some(ctx.ctrl.as_ref()),
            ) {
                if ctx.ctrl.is_cancelled() {
                    out.was_cancelled = true;
                    return Ok(false);
                }
                return Err(err);
            }
        }
        return Ok(true);
    }
    Ok(false)
}

fn record_oversized_local_meta(
    ctx: &LocalScanCtx,
    rel_path: &str,
    fsize: i64,
    dst_meta: &Path,
    out: &mut FullLocalScanOutcome,
) {
    if !ctx.dry_run {
        crate::metrics::record_oversized_meta_skipped("full", "local_mount");
        tracing::warn!(
            task_id = %ctx.scoped_task.id,
            rel_path = %rel_path,
            file_size = fsize,
            limit_mb = ctx.scoped_task.max_meta_size_mb,
            mode = "full",
            source = "local_mount",
            "Skipped oversized metadata file"
        );
    }
    out.meta_oversize_skipped += 1;
    if out.oversized_meta_items.len() < 200 {
        out.oversized_meta_items.push(OversizedMetaSummary {
            rel_path: rel_path.to_string(),
            file_size: fsize,
            limit_mb: ctx.scoped_task.max_meta_size_mb,
        });
    }
    if out.sample_actions.len() < ctx.sample_room {
        let size_mb = fsize as f64 / (1024.0 * 1024.0);
        out.sample_actions.push(format!(
            "[跳过超大元数据] {} ({:.1} MB > {} MB)",
            rel_path, size_mb, ctx.scoped_task.max_meta_size_mb
        ));
    }
    if !ctx.dry_run
        && ctx.scoped_task.oversized_meta_approval_enabled
        && out.pending_oversized_meta.len() < 200
    {
        out.pending_oversized_meta.push(PendingOversizedMetaItem {
            item_key: build_full_local_oversized_meta_item_key(
                &ctx.scoped_task.local_mount_root,
                rel_path,
            ),
            drive_id: ctx.scoped_task.drive_id.clone(),
            file_id: String::new(),
            rel_path: rel_path.to_string(),
            full_cloud_path: rel_path.to_string(),
            dst_path: dst_meta.to_string_lossy().to_string(),
            local_mount_root: ctx.scoped_task.local_mount_root.clone(),
            use_local_mount: true,
            file_size: fsize,
            limit_mb: ctx.scoped_task.max_meta_size_mb,
        });
    }
}

pub(in crate::engine) fn build_full_local_oversized_meta_item_key(
    mapping_root: &str,
    rel_path: &str,
) -> String {
    let mut norm_root = mapping_root.trim().replace('\\', "/");
    if let Some(stripped) = norm_root.strip_prefix("//?/") {
        norm_root = stripped.to_string();
    }
    let norm_root = norm_root.trim_end_matches('/');
    let norm_rel = rel_path.trim().replace('\\', "/");
    let norm_rel = norm_rel.trim_start_matches('/');
    if norm_root.is_empty() {
        norm_rel.to_string()
    } else {
        format!("{}/{}", norm_root, norm_rel)
    }
}
