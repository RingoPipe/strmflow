use super::super::state::{FullLocalScanOutcome, LocalScanCtx};
use super::meta::reconcile_full_local_meta_file;
use crate::models::DownstreamChangeEvent;
use crate::path_utils::PathLookupSet;
use crate::strm::{
    build_strm_content, file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords,
    write_strm_if_changed, ScopedRootValidator, StrmWriteOutcome,
};
use anyhow::Result;
use std::path::Path;
use std::time::{Duration, Instant};
use walkdir::WalkDir;

pub(super) fn scan_full_local_blocking(mut ctx: LocalScanCtx) -> Result<FullLocalScanOutcome> {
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
        report_scan_progress_if_due(&mut ctx, out.strm_created);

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
        let is_strm = ctx.rules.strm_exts.contains(&ext);
        let is_meta = !is_strm && ctx.rules.meta_exts.contains(&ext);
        if !is_strm && !is_meta {
            continue;
        }
        let src_md = entry.metadata().ok();
        let fsize = src_md
            .as_ref()
            .map_or(0, |md| i64::try_from(md.len()).unwrap_or(i64::MAX));

        if is_strm {
            process_local_strm_file(
                &ctx,
                &mut strm_validator,
                full_src,
                rel_path,
                fsize,
                &mut out,
            )?;
        } else if reconcile_full_local_meta_file(
            &ctx,
            &rel_path,
            &entry,
            src_md.as_ref(),
            fsize,
            &mut out,
        )? {
            out.meta_downloaded += 1;
        }
        if out.was_cancelled {
            break;
        }
    }

    out.scanned_entries_total = ctx.cur_scanned;
    out.last_progress_report = ctx.cur_last_report;
    Ok(out)
}

fn report_scan_progress_if_due(ctx: &mut LocalScanCtx, strm_created: usize) {
    if ctx.cur_scanned.is_multiple_of(250)
        || ctx.cur_last_report.elapsed() >= Duration::from_secs(3)
    {
        ctx.cur_last_report = Instant::now();
        let phase_msg = format!(
            "已扫描 {} 项（新建 {} STRM）",
            ctx.cur_scanned,
            ctx.base_strm_created + strm_created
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
}

fn process_local_strm_file(
    ctx: &LocalScanCtx,
    strm_validator: &mut ScopedRootValidator,
    full_src: &Path,
    rel_path: String,
    fsize: i64,
    out: &mut FullLocalScanOutcome,
) -> Result<()> {
    if fsize > 0 && fsize < ctx.rules.min_bytes {
        return Ok(());
    }
    let sp = match strm_validator.target_strm_path(&rel_path) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe STRM path in local full sync");
            out.errors.push(format!("{}: {}", rel_path, e));
            return Ok(());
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
    Ok(())
}
