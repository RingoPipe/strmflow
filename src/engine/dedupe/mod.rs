mod dir_merge;
mod file_exec;
mod file_plan;
mod prune;
mod state;

#[cfg(test)]
pub(super) use file_exec::acquire_permit_cancellable;
pub(super) use state::{DedupeExecutionContext, DedupePoolConfig};

use super::lifecycle::ActiveJobGuard;
use super::locks::lock_mutex_cancellable;
use super::SyncCoordinator;
#[cfg(test)]
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;

impl SyncCoordinator {
    /// Spawn a background cloud deduplication / merge job for a drive.
    /// Returns `Ok(true)` if a new background job was started, or `Ok(false)` if a `drive_dedupe`
    /// job is already running on this drive. Validates drive & writable accounts synchronously.
    pub async fn spawn_reconcile_drive_duplicates(
        &self,
        drive_id: &str,
        mut opts: DriveDedupeOptions,
    ) -> Result<bool> {
        opts.dry_run = false;
        let Some(job_guard) = self.try_begin_unique_job(
            "drive_dedupe",
            drive_id,
            drive_id,
            "批量整合去重",
            "正在校验网盘与可写号池...",
        ) else {
            return Ok(false);
        };

        let (drive, acc) = load_drive_and_account(self, drive_id).await?;
        let explicit_wp = explicit_write_pool(&opts);
        let (write_accts, _, _, _) = self
            .resolve_drive_write_pool(&drive, &acc, explicit_wp, true)
            .await;
        validate_write_accounts(&acc, explicit_wp, &write_accts)?;

        let eff_write_conc = Self::resolve_cloud_write_streams(
            opts.concurrency,
            write_accts.len(),
            opts.allow_over_cap,
        );
        let init_phase = format!(
            "正在合并同名目录与清理重复文件（{} 写入流 · 载体 {} 可写号）...",
            eff_write_conc,
            write_accts.len()
        );
        self.update_job_metadata(job_guard.id(), &drive.drive_name, &init_phase);
        let coord = self.clone();
        let did = drive.drive_id.clone();
        let dname = drive.drive_name.clone();
        Ok(self.spawn_background_task(async move {
            let _guard = job_guard;
            let jid = _guard.id().to_string();
            let ctrl = _guard.control();
            if let Err(e) =
                reconcile_drive_duplicates_with_job(&coord, &did, &opts, Some((jid, ctrl)), None)
                    .await
            {
                coord.emit_log(
                    "ERROR",
                    "Dedupe",
                    format!("网盘 '{}' 批量整合失败: {}", dname, e),
                );
            }
        }))
    }

    pub async fn reconcile_drive_duplicates(
        &self,
        drive_id: &str,
        opts: &DriveDedupeOptions,
    ) -> Result<DriveDedupeReport> {
        self.reconcile_drive_duplicates_with_control(drive_id, opts, None)
            .await
    }

    pub async fn reconcile_drive_duplicates_with_control(
        &self,
        drive_id: &str,
        opts: &DriveDedupeOptions,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveDedupeReport> {
        reconcile_drive_duplicates_with_job(self, drive_id, opts, None, parent_ctrl).await
    }

    #[cfg(test)]
    pub(super) async fn execute_dedupe_on_nodes(
        &self,
        ctx: DedupeExecutionContext<'_>,
    ) -> Result<(DriveDedupeReport, Vec<RcloneRefreshHint>)> {
        file_exec::execute_dedupe_on_nodes(self, ctx).await
    }
}

fn explicit_write_pool(opts: &DriveDedupeOptions) -> Option<&str> {
    let trimmed = opts.write_pool_id.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn validate_write_accounts(
    acc: &GoogleAccount,
    explicit_wp: Option<&str>,
    write_accts: &[GoogleAccount],
) -> Result<()> {
    if !write_accts.is_empty() {
        return Ok(());
    }
    if explicit_wp.is_some() {
        bail!(
            "所选写入号池内没有可用的内容管理员/管理员账号（可能均已开启只读保护锁或仅为查看者），无法执行真实云端整合"
        );
    }
    bail!(
        "账号 '{}' 已开启只读保护锁或缺少写权限，且当前网盘号池内无可用内容管理员账号，无法执行真实云端整合（可先使用 Dry-Run 预览，或配置内容管理员可写号池 / 关闭主账号只读锁）",
        acc.name
    );
}

async fn load_drive_and_account(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<(DriveRecord, GoogleAccount)> {
    let drive_id_owned = drive_id.to_string();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_owned)?
                .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_owned))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("Google 账号 '{}' 不存在", drive.account_id))?;
            Ok((drive, acc))
        })
        .await
}

async fn resolve_dedupe_pools_and_validate(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    acc: &GoogleAccount,
    opts: &DriveDedupeOptions,
) -> Result<DedupePoolConfig> {
    let (read_accts, read_pkey, read_strat, _rc, read_cd) =
        coord.resolve_drive_read_pool(drive, acc).await;
    let explicit_wp = explicit_write_pool(opts);
    let (write_accts, write_pkey, write_strat, write_cd) = coord
        .resolve_drive_write_pool(drive, acc, explicit_wp, true)
        .await;
    if !opts.dry_run {
        validate_write_accounts(acc, explicit_wp, &write_accts)?;
    }
    let eff_conc = SyncCoordinator::resolve_cloud_write_streams(
        opts.concurrency,
        write_accts.len(),
        opts.allow_over_cap,
    )
    .max(1);
    Ok(DedupePoolConfig {
        read_accts: Arc::new(read_accts),
        read_pkey,
        read_strat,
        read_cd,
        write_accts: Arc::new(write_accts),
        write_pkey,
        write_strat,
        write_cd,
        eff_conc,
    })
}

fn init_dedupe_job_control(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    opts: &DriveDedupeOptions,
    pool: &DedupePoolConfig,
    existing_job: Option<(String, Arc<JobControl>)>,
    parent_ctrl: Option<&JobControl>,
) -> (
    Option<ActiveJobGuard>,
    Option<String>,
    Option<Arc<JobControl>>,
) {
    if let Some((jid, ctrl)) = existing_job {
        return (None, Some(jid), Some(ctrl));
    }
    if !opts.dry_run {
        let init_phase = format!(
            "正在合并同名目录与清理重复文件（{} 写入流 · 载体 {} 可写号）...",
            pool.eff_conc,
            pool.write_accts.len()
        );
        let g = coord.begin_job(
            "drive_dedupe",
            &drive.drive_id,
            &drive.drive_name,
            "批量整合去重",
            &init_phase,
        );
        let jid = g.id().to_string();
        let ctrl = g.control();
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }
        return (Some(g), Some(jid), Some(ctrl));
    }
    if let Some(p) = parent_ctrl {
        let ctrl = Arc::new(JobControl::new());
        p.link_child(&ctrl);
        return (None, None, Some(ctrl));
    }
    (None, None, None)
}

async fn load_scoped_dedupe_nodes(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    opts: &DriveDedupeOptions,
) -> Result<Vec<CloudNode>> {
    let drive_root_path = format!("/{}", drive.drive_name.trim_matches('/'));
    let scope_prefix = if opts.path_prefix.trim().is_empty() || opts.path_prefix.trim() == "/" {
        drive_root_path.clone()
    } else {
        SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &opts.path_prefix)
    };
    let rel_segments: Vec<String> =
        SyncCoordinator::strip_monitor_scope(&scope_prefix, &drive_root_path)
            .map(|rel| {
                rel.split('/')
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

    if rel_segments.is_empty() {
        coord.db.list_all_drive_nodes(&drive.drive_id).await
    } else {
        coord
            .db
            .list_drive_nodes_for_scope(&drive.drive_id, &rel_segments)
            .await
    }
}

fn total_dedupe_ops(report: &DriveDedupeReport) -> usize {
    report.dirs_merged
        + report.children_moved
        + report.duplicate_dirs_trashed
        + report.identical_files_trashed
        + report.mismatch_files_trashed
        + report.mismatch_files_renamed
        + report.zero_byte_files_trashed
        + report.empty_dirs_trashed
}

fn log_dedupe_summary(coord: &SyncCoordinator, drive_name: &str, report: &DriveDedupeReport) {
    coord.emit_log(
        if report.errors.is_empty() {
            "SUCCESS"
        } else {
            "WARN"
        },
        "Dedupe",
        format!(
            "网盘 '{}' 批量整合完成：合并目录 {}（移动子项 {}，回收空壳 {}），去重一致文件 {}，冲突处理(回收 {}/改名 {}/跳过 {})，回收0B文件 {}，回收空目录 {}，错误 {}，耗时 {}ms",
            drive_name,
            report.dirs_merged,
            report.children_moved,
            report.duplicate_dirs_trashed,
            report.identical_files_trashed,
            report.mismatch_files_trashed,
            report.mismatch_files_renamed,
            report.mismatch_groups_skipped,
            report.zero_byte_files_trashed,
            report.empty_dirs_trashed,
            report.errors.len(),
            report.duration_ms
        ),
    );
}

pub(super) async fn reconcile_drive_duplicates_with_job(
    coord: &SyncCoordinator,
    drive_id: &str,
    opts: &DriveDedupeOptions,
    existing_job: Option<(String, Arc<JobControl>)>,
    parent_ctrl: Option<&JobControl>,
) -> Result<DriveDedupeReport> {
    let existing_job = existing_job.map(|(jid, ctrl)| {
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }
        (jid, ctrl)
    });
    let pre_lock_ctrl = existing_job
        .as_ref()
        .map(|(_, ctrl)| ctrl.as_ref())
        .or(parent_ctrl);

    let maint_lock = coord.maintenance_lock_for_drive(drive_id);
    let _maint_guard = lock_mutex_cancellable(&maint_lock, pre_lock_ctrl).await?;

    let (drive, acc) = load_drive_and_account(coord, drive_id).await?;
    let pool = resolve_dedupe_pools_and_validate(coord, &drive, &acc, opts).await?;
    let (_owned_dedupe_job, dedupe_job_id, dedupe_ctrl) =
        init_dedupe_job_control(coord, &drive, opts, &pool, existing_job, parent_ctrl);

    if dedupe_ctrl.as_deref().is_some_and(|c| c.is_cancelled()) {
        bail!("任务已取消");
    }

    let nodes_vec = load_scoped_dedupe_nodes(coord, &drive, opts).await?;
    let (mut report, rclone_hints) = file_exec::execute_dedupe_on_nodes(
        coord,
        DedupeExecutionContext {
            drive: &drive,
            pool,
            nodes_vec,
            opts,
            control: dedupe_ctrl.as_deref(),
            job_id: dedupe_job_id.as_deref(),
        },
    )
    .await?;

    if !opts.dry_run {
        let total_ops = total_dedupe_ops(&report);
        log_dedupe_summary(coord, &drive.drive_name, &report);

        let dedupe_cancelled = dedupe_ctrl.as_deref().is_some_and(|c| c.is_cancelled());
        let did_bulk_tree_refresh = total_ops >= 500 && drive.is_team_drive && !dedupe_cancelled;
        let bulk_pending_downstream = if did_bulk_tree_refresh {
            if let Some(ref jid) = dedupe_job_id {
                coord.update_job_progress(
                    jid,
                    format!(
                        "整合完成（{} 项），正在并发刷新目录树并推进增量游标...",
                        total_ops
                    ),
                    total_ops,
                    Some(total_ops),
                );
            }
            coord.emit_log(
                "INFO",
                "Dedupe",
                format!(
                    "网盘 '{}' 本次整合产生 {} 项云端变更，自动并发刷新目录树并对账本地任务后再推进游标...",
                    drive.drive_name, total_ops
                ),
            );
            let stopped_msg = format!(
                "网盘 '{}' 整合后自动刷新游标已手动停止（可手动点一次拉取目录树）",
                drive.drive_name
            );
            let err_prefix = format!(
                "网盘 '{}' 整合后自动刷新游标未完成（可手动点一次拉取目录树）",
                drive.drive_name
            );
            prune::refresh_tree_and_reconcile_after_dedupe(
                coord,
                &drive,
                dedupe_job_id.as_deref(),
                true,
                dedupe_ctrl.as_deref(),
                &stopped_msg,
                &err_prefix,
            )
            .await?
        } else {
            Vec::new()
        };

        drop(_maint_guard);
        if !bulk_pending_downstream.is_empty() {
            coord
                .dispatch_pending_downstream(bulk_pending_downstream)
                .await;
        }
        if !did_bulk_tree_refresh && total_ops > 0 && !coord.is_shutting_down() {
            prune::run_small_dedupe_catchup(coord, &drive).await?;
        }
        if total_ops > 0 {
            prune::notify_dedupe_rclone_hints(coord, &drive.drive_name, &rclone_hints, &mut report)
                .await;
        }
    }

    Ok(report)
}
