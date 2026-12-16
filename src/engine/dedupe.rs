use super::locks::lock_mutex_cancellable;
use super::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;

impl SyncCoordinator {
    /// One-click Drive Duplicate Consolidation (Merge Folders + Dedupe Files + Clean 0B Files & Empty Dirs).
    /// - `dry_run = true`: runs exact same graph simulation in memory with zero cloud/DB writes.
    /// - `dry_run = false`: strictly enforces writable accounts (non-read-only & manager/content_manager),
    ///   only trashes (`trashed = true`), and verifies empty folders live against Google Drive API before trashing.
    ///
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

        let drive_id_owned = drive_id.to_string();
        let (drive, acc) = self
            .db
            .run_blocking(move |db| {
                let drive = db
                    .get_drive(&drive_id_owned)?
                    .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id_owned))?;
                let acc = db
                    .get_account(&drive.account_id)?
                    .ok_or_else(|| anyhow!("Google account '{}' not found", drive.account_id))?;
                Ok((drive, acc))
            })
            .await?;

        let explicit_wp = if opts.write_pool_id.trim().is_empty() {
            None
        } else {
            Some(opts.write_pool_id.trim())
        };
        let (write_accts, _, _, _) = self
            .resolve_drive_write_pool(&drive, &acc, explicit_wp, true)
            .await;

        if write_accts.is_empty() {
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
            if let Err(e) = coord
                .reconcile_drive_duplicates_with_job(&did, &opts, Some((jid, ctrl)), None)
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
        self.reconcile_drive_duplicates_with_job(drive_id, opts, None, parent_ctrl)
            .await
    }

    pub(super) async fn reconcile_drive_duplicates_with_job(
        &self,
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

        let maint_lock = self.maintenance_lock_for_drive(drive_id);
        let _maint_guard = lock_mutex_cancellable(&maint_lock, pre_lock_ctrl).await?;

        let drive_id_owned = drive_id.to_string();
        let (drive, acc) = self
            .db
            .run_blocking(move |db| {
                let drive = db
                    .get_drive(&drive_id_owned)?
                    .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id_owned))?;
                let acc = db
                    .get_account(&drive.account_id)?
                    .ok_or_else(|| anyhow!("Google account '{}' not found", drive.account_id))?;
                Ok((drive, acc))
            })
            .await?;

        let (read_accts, read_pkey, read_strat, _rc, read_cd) =
            self.resolve_drive_read_pool(&drive, &acc).await;
        let explicit_wp = if opts.write_pool_id.trim().is_empty() {
            None
        } else {
            Some(opts.write_pool_id.trim())
        };
        let (write_accts, write_pkey, write_strat, write_cd) = self
            .resolve_drive_write_pool(&drive, &acc, explicit_wp, true)
            .await;

        if !opts.dry_run && write_accts.is_empty() {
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

        let eff_write_conc = Self::resolve_cloud_write_streams(
            opts.concurrency,
            write_accts.len(),
            opts.allow_over_cap,
        );

        let (_owned_dedupe_job, dedupe_job_id, dedupe_ctrl) =
            if let Some((jid, ctrl)) = existing_job {
                (None, Some(jid), Some(ctrl))
            } else if !opts.dry_run {
                let init_phase = format!(
                    "正在合并同名目录与清理重复文件（{} 写入流 · 载体 {} 可写号）...",
                    eff_write_conc,
                    write_accts.len()
                );
                let g = self.begin_job(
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
                (Some(g), Some(jid), Some(ctrl))
            } else if let Some(p) = parent_ctrl {
                let ctrl = Arc::new(JobControl::new());
                p.link_child(&ctrl);
                (None, None, Some(ctrl))
            } else {
                (None, None, None)
            };

        if dedupe_ctrl.as_deref().is_some_and(|c| c.is_cancelled()) {
            bail!("任务已取消");
        }

        // Read a consistent point-in-time snapshot inside a deferred SQLite WAL read transaction
        // without acquiring `drive_locks`, loading only the requested subtree when scoped.
        let drive_root_path = format!("/{}", drive.drive_name.trim_matches('/'));
        let scope_prefix = if opts.path_prefix.trim().is_empty() || opts.path_prefix.trim() == "/" {
            drive_root_path.clone()
        } else {
            Self::normalize_monitor_prefix(&drive.drive_name, &opts.path_prefix)
        };
        let rel_segments: Vec<String> = Self::strip_monitor_scope(&scope_prefix, &drive_root_path)
            .map(|rel| {
                rel.split('/')
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let nodes_vec = if rel_segments.is_empty() {
            self.db.list_all_drive_nodes(drive_id).await?
        } else {
            self.db
                .list_drive_nodes_for_scope(drive_id, &rel_segments)
                .await?
        };
        let (mut report, rclone_hints) = self
            .execute_dedupe_on_nodes(
                &drive,
                Arc::new(read_accts),
                read_pkey,
                read_strat,
                read_cd,
                Arc::new(write_accts),
                write_pkey,
                write_strat,
                write_cd,
                eff_write_conc,
                nodes_vec,
                opts,
                dedupe_ctrl.as_deref(),
                dedupe_job_id.as_deref(),
            )
            .await?;

        if !opts.dry_run {
            let total_ops = report.dirs_merged
                + report.children_moved
                + report.duplicate_dirs_trashed
                + report.identical_files_trashed
                + report.mismatch_files_trashed
                + report.mismatch_files_renamed
                + report.zero_byte_files_trashed
                + report.empty_dirs_trashed;
            self.emit_log(
                if report.errors.is_empty() {
                    "SUCCESS"
                } else {
                    "WARN"
                },
                "Dedupe",
                format!(
                    "网盘 '{}' 批量整合完成：合并目录 {}（移动子项 {}，回收空壳 {}），去重一致文件 {}，冲突处理(回收 {}/改名 {}/跳过 {})，回收0B文件 {}，回收空目录 {}，错误 {}，耗时 {}ms",
                    drive.drive_name,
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
            // If bulk dedupe generated >=500 cloud mutations on a Shared Drive, immediately run a fast
            // pooled two-phase lockless full-tree refresh to advance `start_page_token` to latest so
            // subsequent incremental syncs / PreTreeSyncCatchup do not choke replaying tens of thousands
            // of self-generated changes.
            let dedupe_cancelled = dedupe_ctrl
                .as_deref()
                .map(|c| c.is_cancelled())
                .unwrap_or(false);
            let mut bulk_pending_downstream = Vec::new();
            let did_bulk_tree_refresh =
                total_ops >= 500 && drive.is_team_drive && !dedupe_cancelled;
            if did_bulk_tree_refresh {
                if let Some(ref jid) = dedupe_job_id {
                    self.update_job_progress(
                        jid,
                        format!(
                            "整合完成（{} 项），正在并发刷新目录树并推进增量游标...",
                            total_ops
                        ),
                        total_ops,
                        Some(total_ops),
                    );
                }
                self.emit_log(
                    "INFO",
                    "Dedupe",
                    format!(
                        "网盘 '{}' 本次整合产生 {} 项云端变更，自动并发刷新目录树并对账本地任务后再推进游标...",
                        drive.drive_name, total_ops
                    ),
                );
                match self
                    .pull_drive_full_tree_two_phase_with_control(
                        drive_id,
                        dedupe_job_id.as_deref(),
                        false,
                        true,
                        true,
                        dedupe_ctrl.as_deref(),
                    )
                    .await
                {
                    Ok(Some(outcome)) => {
                        let cfg = self.db.load_config()?;
                        let tasks: Vec<SyncTask> = self
                            .db
                            .list_tasks()
                            .await?
                            .into_iter()
                            .filter(|t| t.enabled && t.drive_id == drive_id)
                            .collect();
                        match self
                            .reconcile_tasks_after_tree_rebuild(
                                drive_id,
                                outcome,
                                tasks,
                                &cfg,
                                dedupe_ctrl.as_deref(),
                            )
                            .await
                        {
                            Ok((_, _, mut pd)) => {
                                bulk_pending_downstream.append(&mut pd);
                            }
                            Err(e) => {
                                self.emit_log(
                                    "WARN",
                                    "Dedupe",
                                    format!(
                                        "网盘 '{}' 整合后多任务本地对账未完成（游标已暂缓推进）: {}",
                                        drive.drive_name, e
                                    ),
                                );
                            }
                        }
                    }
                    Ok(None) => {
                        self.emit_log(
                            "WARN",
                            "Dedupe",
                            format!(
                                "网盘 '{}' 整合后自动刷新游标已手动停止（可手动点一次拉取目录树）",
                                drive.drive_name
                            ),
                        );
                    }
                    Err(e) => {
                        self.emit_log(
                            "WARN",
                            "Dedupe",
                            format!(
                                "网盘 '{}' 整合后自动刷新游标未完成（可手动点一次拉取目录树）: {}",
                                drive.drive_name, e
                            ),
                        );
                    }
                }
            }
            drop(_maint_guard);
            if !bulk_pending_downstream.is_empty() {
                self.dispatch_pending_downstream(bulk_pending_downstream)
                    .await;
            }
            // For smaller dedupe runs (<500 ops, non-team-drive, or cancelled runs with partial
            // cloud mutations), trigger a catchup decoupled from `dedupe_ctrl` (but still bound to
            // server shutdown) so SQLite `gd_nodes`, `start_page_token`, and local STRM files stay
            // aligned with completed cloud writes.
            if !did_bulk_tree_refresh && total_ops > 0 && !self.is_shutting_down() {
                let sd = self.shutdown_linked_control();
                let has_token = self
                    .db
                    .get_drive(drive_id)
                    .await
                    .ok()
                    .flatten()
                    .map(|d| !d.start_page_token.trim().is_empty())
                    .unwrap_or(false);
                if has_token {
                    if let Err(e) = self
                        .run_drive_incremental_sync_with_job(
                            drive_id,
                            "DedupeCatchup",
                            false,
                            None,
                            Some(sd.control()),
                        )
                        .await
                    {
                        self.emit_log(
                            "WARN",
                            "Dedupe",
                            format!(
                                "网盘 '{}' 整合后增量同步追平未完成（将在下轮增量自动补齐）: {}",
                                drive.drive_name, e
                            ),
                        );
                    }
                } else {
                    match self
                        .pull_drive_full_tree_two_phase_with_control(
                            drive_id,
                            None,
                            false,
                            true,
                            false,
                            Some(sd.control()),
                        )
                        .await
                    {
                        Ok(Some(outcome)) => {
                            let cfg = self.db.load_config()?;
                            let tasks: Vec<SyncTask> = self
                                .db
                                .list_tasks()
                                .await?
                                .into_iter()
                                .filter(|t| t.enabled && t.drive_id == drive_id)
                                .collect();
                            match self
                                .reconcile_tasks_after_tree_rebuild(
                                    drive_id,
                                    outcome,
                                    tasks,
                                    &cfg,
                                    Some(sd.control()),
                                )
                                .await
                            {
                                Ok((_, _, pending_downstream)) => {
                                    if !pending_downstream.is_empty() {
                                        self.dispatch_pending_downstream(pending_downstream).await;
                                    }
                                }
                                Err(e) => {
                                    self.emit_log(
                                        "WARN",
                                        "Dedupe",
                                        format!(
                                            "网盘 '{}' 整合后多任务本地对账未完成（游标已暂缓推进）: {}",
                                            drive.drive_name, e
                                        ),
                                    );
                                }
                            }
                        }
                        Ok(None) => {
                            self.emit_log(
                                "WARN",
                                "Dedupe",
                                format!(
                                    "网盘 '{}' 整合后全量目录树刷新已停止（可手动执行一次拉取目录树）",
                                    drive.drive_name
                                ),
                            );
                        }
                        Err(e) => {
                            self.emit_log(
                                "WARN",
                                "Dedupe",
                                format!(
                                    "网盘 '{}' 整合后全量目录树刷新未完成（可手动执行一次拉取目录树）: {}",
                                    drive.drive_name, e
                                ),
                            );
                        }
                    }
                }
            }
            if total_ops > 0 && !rclone_hints.is_empty() {
                if let Ok(cfg) = self.db.load_config() {
                    let rc_logs = self
                        .dispatcher
                        .notify_rclone(
                            &cfg.rclone_shared_mappings,
                            &cfg.rclone_targets,
                            &rclone_hints,
                            true,
                        )
                        .await;
                    for msg in rc_logs {
                        self.emit_log("INFO", "Rclone", msg.clone());
                        if report.actions.len() < 320 {
                            report.actions.push(DedupeActionItem {
                                kind: "rclone_refresh".into(),
                                path: drive.drive_name.clone(),
                                node_id: String::new(),
                                detail: msg,
                            });
                        }
                    }
                }
            }
        }

        Ok(report)
    }
}
