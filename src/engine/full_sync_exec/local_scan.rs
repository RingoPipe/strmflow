use super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::state::{FullLocalScanOutcome, FullSyncRunCtx, FullSyncRunState, LocalScanCtx};
use crate::metadata::{evaluate_alive_metadata, AliveMetaDecision, AliveMetaInput};
use crate::models::*;
use crate::path_utils::PathLookupSet;
use crate::strm::{
    build_strm_content, file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords,
    write_strm_if_changed, ScopedRootValidator, StrmWriteOutcome,
};
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use walkdir::WalkDir;

pub(super) async fn run_full_local_mapping_scan(
    coord: &SyncCoordinator,
    task: &SyncTask,
    scoped_task: &SyncTask,
    m_strm_root: &Path,
    ctx: &FullSyncRunCtx<'_>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    let mount_root_str = scoped_task.local_mount_root.trim().to_string();
    if mount_root_str.is_empty() {
        bail!(
            "本地扫描模式要求有效的挂载源目录，当前 '{}' 不存在",
            scoped_task.local_mount_root
        );
    }
    let mount_root = PathBuf::from(&mount_root_str);
    coord.update_job_progress(
        ctx.task_job_id,
        format!("正在扫描本地目录 {}...", mount_root.display()),
        state.scanned_entries_total,
        None,
    );

    let scan_ctx = LocalScanCtx {
        coord: coord.clone(),
        ctrl: ctx.task_ctrl.clone(),
        job_id: ctx.task_job_id.to_string(),
        task_name: task.name.clone(),
        scoped_task: scoped_task.clone(),
        mount_root,
        m_strm_root: m_strm_root.to_path_buf(),
        rules: ctx.rules.clone(),
        dry_run: ctx.dry_run,
        skip_empty_history: ctx.skip_empty_history,
        cur_scanned: state.scanned_entries_total,
        cur_last_report: state.last_progress_report,
        base_strm_created: state.stats.strm_created,
        sample_room: MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len()),
    };

    let scan_res = tokio::task::spawn_blocking(move || scan_full_local_blocking(scan_ctx))
        .await
        .map_err(|e| anyhow!("本地扫描任务异常: {}", e))??;

    state.was_cancelled = scan_res.was_cancelled;
    state.scanned_entries_total = scan_res.scanned_entries_total;
    state.last_progress_report = scan_res.last_progress_report;
    state.stats.strm_created += scan_res.strm_created;
    state.stats.strm_updated += scan_res.strm_updated;
    state.stats.meta_downloaded += scan_res.meta_downloaded;
    state.stats.meta_oversize_skipped += scan_res.meta_oversize_skipped;
    let oversize_room = 200usize.saturating_sub(state.stats.oversized_meta_items.len());
    state.stats.oversized_meta_items.extend(
        scan_res
            .oversized_meta_items
            .into_iter()
            .take(oversize_room),
    );
    let pending_room = 200usize.saturating_sub(state.pending_oversized_meta.len());
    state.pending_oversized_meta.extend(
        scan_res
            .pending_oversized_meta
            .into_iter()
            .take(pending_room),
    );
    state.stats.sample_actions.extend(scan_res.sample_actions);
    state.stats.errors.extend(scan_res.errors);
    state.downstream_events.extend(scan_res.downstream_events);
    state
        .expected_strm_paths
        .extend_from(scan_res.expected_strm_paths);
    state
        .expected_meta_paths
        .extend_from(scan_res.expected_meta_paths);
    Ok(())
}

fn scan_full_local_blocking(mut ctx: LocalScanCtx) -> Result<FullLocalScanOutcome> {
    let mount_root_str = ctx.scoped_task.local_mount_root.trim();
    let policy = crate::path_confinement::LocalConfinementPolicy::from_coordinator(&ctx.coord);
    crate::path_confinement::validate_local_root_with_policy(&policy, mount_root_str, true)?;
    let mut strm_validator = ScopedRootValidator::new(&ctx.m_strm_root)?;
    let mut out = FullLocalScanOutcome {
        was_cancelled: false,
        scanned_entries_total: ctx.cur_scanned,
        last_progress_report: ctx.cur_last_report,
        strm_created: 0,
        strm_updated: 0,
        meta_downloaded: 0,
        meta_oversize_skipped: 0,
        oversized_meta_items: Vec::new(),
        pending_oversized_meta: Vec::new(),
        sample_actions: Vec::new(),
        errors: Vec::new(),
        downstream_events: Vec::new(),
        expected_strm_paths: PathLookupSet::new(),
        expected_meta_paths: PathLookupSet::new(),
    };

    for entry in WalkDir::new(&ctx.mount_root).into_iter().flatten() {
        if ctx.ctrl.is_cancelled() {
            out.was_cancelled = true;
            break;
        }
        ctx.cur_scanned += 1;
        if ctx.cur_scanned.is_multiple_of(250)
            || ctx.cur_last_report.elapsed() >= Duration::from_secs(3)
        {
            ctx.cur_last_report = Instant::now();
            let phase_msg = format!(
                "已扫描 {} 项（新建 {} STRM）",
                ctx.cur_scanned,
                ctx.base_strm_created + out.strm_created
            );
            ctx.coord
                .update_job_progress(&ctx.job_id, phase_msg.clone(), ctx.cur_scanned, None);
            if !ctx.skip_empty_history {
                ctx.coord.emit_log(
                    "INFO",
                    "TaskSync",
                    format!("任务 '{}' 本地扫描进度：{}", ctx.task_name, phase_msg),
                );
            }
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let full_src = entry.path();
        let Ok(rel_os) = full_src.strip_prefix(&ctx.mount_root) else {
            continue;
        };
        let rel_path = rel_os.to_string_lossy().replace('\\', "/");
        if is_excluded_by_keywords(&rel_path, &ctx.rules.exclude_kws)
            || (ctx.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
        {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        let ext = file_ext_lower(&fname);
        let fsize = entry.metadata().map(|md| md.len() as i64).unwrap_or(0);

        if ctx.rules.strm_exts.contains(&ext) {
            if fsize > 0 && fsize < ctx.rules.min_bytes {
                continue;
            }
            let sp = match strm_validator.target_strm_path(&rel_path) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe STRM path in local full sync");
                    out.errors.push(format!("{}: {}", rel_path, e));
                    continue;
                }
            };
            out.expected_strm_paths.insert(&sp);
            let link = build_strm_content(&ctx.scoped_task, &full_src.to_string_lossy(), &rel_path);
            match write_strm_if_changed(
                &sp,
                &link,
                ctx.scoped_task.force_overwrite_strm,
                ctx.dry_run,
            )? {
                StrmWriteOutcome::Created => {
                    out.strm_created += 1;
                    if out.sample_actions.len() < ctx.sample_room {
                        out.sample_actions.push(format!("[+STRM] {}", rel_path));
                    }
                    out.downstream_events.push(DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: rel_path,
                        local_path: sp.to_string_lossy().to_string(),
                        file_size: fsize,
                    });
                }
                StrmWriteOutcome::Updated => {
                    out.strm_updated += 1;
                    if out.sample_actions.len() < ctx.sample_room {
                        out.sample_actions.push(format!("[~STRM] {}", rel_path));
                    }
                }
                StrmWriteOutcome::Unchanged => {}
            }
        } else if ctx.rules.meta_exts.contains(&ext)
            && reconcile_full_local_meta_file(&ctx, &rel_path, &entry, fsize, &mut out)?
        {
            out.meta_downloaded += 1;
        }
    }

    out.scanned_entries_total = ctx.cur_scanned;
    out.last_progress_report = ctx.cur_last_report;
    Ok(out)
}

fn reconcile_full_local_meta_file(
    ctx: &LocalScanCtx,
    rel_path: &str,
    entry: &walkdir::DirEntry,
    fsize: i64,
    out: &mut FullLocalScanOutcome,
) -> Result<bool> {
    let dst_meta = match SyncCoordinator::join_rel(&ctx.m_strm_root, rel_path) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe metadata path in local full sync");
            out.errors.push(format!("{}: {}", rel_path, e));
            return Ok(false);
        }
    };
    out.expected_meta_paths.insert(&dst_meta);
    let dst_exists = dst_meta.exists();
    let same = dst_exists && dst_meta.metadata().map(|md| md.len() as i64).unwrap_or(-1) == fsize;
    let src_mtime = entry
        .metadata()
        .ok()
        .and_then(|md| md.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let dst_mtime = dst_meta
        .metadata()
        .and_then(|md| md.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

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
            crate::path_utils::atomic_copy_file(entry.path(), &dst_meta, None)?;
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
