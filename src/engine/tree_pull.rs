use super::helpers::{
    count_retryable_apply_errors, is_pure_attribute_touch, should_use_sync_rclone_barrier,
};
use super::incremental::PendingTaskDownstream;
use super::lifecycle::ActiveJobGuard;
use super::locks::{lock_mutex_cancellable, lock_mutex_owned_cancellable, sleep_cancellable};
use super::overlay::StagedTreeOverlay;
use super::{SyncCoordinator, MAX_CONSECUTIVE_TOKEN_DEFERRALS};
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) struct TreeRebuildOutcome {
    pub(super) drive: DriveRecord,
    pub(super) token_before: String,
    pub(super) window_change_count: usize,
    pub(super) needs_reconcile: bool,
    pub(super) rclone_hints: Vec<RcloneRefreshHint>,
    pub(super) changed_paths: Vec<String>,
    pub(super) has_unresolved_delete: bool,
    pub(super) pending_window_token: Option<String>,
    pub(super) deferred_window_changes: Vec<DriveChangeEntry>,
}

impl SyncCoordinator {
    /// Synchronously registers the `tree_pull` ActiveJob before spawning so `/api/jobs/active`
    /// already contains the job before HTTP 200 returns. Returns `Ok(false)` if already pulling.
    pub async fn spawn_pull_drive_full_tree(&self, drive_id: &str) -> Result<bool> {
        self.spawn_pull_drive_full_tree_ex(drive_id, false).await
    }

    pub async fn spawn_pull_drive_full_tree_ex(
        &self,
        drive_id: &str,
        continue_calibrate: bool,
    ) -> Result<bool> {
        let action_label = if continue_calibrate {
            "全量拉取目录树（续探）"
        } else {
            "全量拉取目录树"
        };
        let init_phase = "正在准备从 Google Drive 拉取节点列表...";
        let Some(job_guard) =
            self.try_begin_unique_job("tree_pull", drive_id, drive_id, action_label, init_phase)
        else {
            return Ok(false);
        };
        let drive = self
            .db
            .get_drive(drive_id)
            .await?
            .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id))?;
        self.update_job_metadata(job_guard.id(), &drive.drive_name, init_phase);
        let coord = self.clone();
        let did = drive.drive_id.clone();
        Ok(self.spawn_background_task(async move {
            let _guard = job_guard;
            let jid = _guard.id().to_string();
            if let Err(e) = coord
                .pull_drive_full_tree_with_job(&did, Some(&jid), continue_calibrate, None)
                .await
            {
                coord.emit_log(
                    "ERROR",
                    "TreeSync",
                    format!("拉取目录树失败 ({}): {}", did, e),
                );
            }
        }))
    }

    #[allow(dead_code)]
    pub async fn pull_drive_full_tree(&self, drive_id: &str) -> Result<DriveRecord> {
        self.pull_drive_full_tree_with_control(drive_id, None).await
    }

    pub async fn pull_drive_full_tree_with_control(
        &self,
        drive_id: &str,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveRecord> {
        self.pull_drive_full_tree_with_job(drive_id, None, false, parent_ctrl)
            .await
    }

    pub(super) async fn pull_drive_full_tree_with_job(
        &self,
        drive_id: &str,
        existing_job_id: Option<&str>,
        continue_calibrate: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveRecord> {
        let job_ctrl = existing_job_id.and_then(|jid| self.get_job_control(jid));
        if let (Some(p), Some(ctrl)) = (parent_ctrl, job_ctrl.as_ref()) {
            p.link_child(ctrl);
        }
        let effective_ctrl = job_ctrl.as_deref().or(parent_ctrl);

        let maint_lock = self.maintenance_lock_for_drive(drive_id);
        let _maint_guard = lock_mutex_cancellable(&maint_lock, effective_ctrl).await?;

        let drive = self
            .db
            .get_drive(drive_id)
            .await?
            .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id))?;
        let had_prior_token = !drive.start_page_token.trim().is_empty();

        let Some(outcome) = self
            .pull_drive_full_tree_two_phase_with_control(
                drive_id,
                existing_job_id,
                continue_calibrate,
                had_prior_token,
                true,
                effective_ctrl,
            )
            .await?
        else {
            return Ok(drive);
        };
        if effective_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
            bail!("任务已取消");
        }

        let mut pending_downstream: Vec<PendingTaskDownstream> = Vec::new();
        let mut reconcile_all_ok = true;
        if had_prior_token && (outcome.window_change_count > 0 || outcome.needs_reconcile) {
            let cfg = self.db.load_config()?;
            let tasks: Vec<SyncTask> = self
                .db
                .list_tasks()
                .await?
                .into_iter()
                .filter(|t| t.enabled && t.drive_id == drive_id)
                .collect();
            let affected_tasks = Self::select_affected_tasks_for_window_changes(
                &tasks,
                &outcome.drive.drive_name,
                &outcome.changed_paths,
                outcome.has_unresolved_delete,
            );

            if !affected_tasks.is_empty() {
                // Run Rclone barrier OUTSIDE `drive_locks` while still completing before local mount reads.
                let need_sync_rclone = should_use_sync_rclone_barrier(&affected_tasks, &cfg);
                if !outcome.rclone_hints.is_empty() {
                    let notify_fut = self.dispatcher.notify_rclone(
                        &cfg.rclone_shared_mappings,
                        &cfg.rclone_targets,
                        &outcome.rclone_hints,
                        need_sync_rclone,
                    );
                    let rc_logs = if let Some(c) = effective_ctrl {
                        tokio::select! {
                            biased;
                            _ = c.cancelled() => bail!("任务已取消"),
                            logs = notify_fut => logs,
                        }
                    } else {
                        notify_fut.await
                    };
                    let did_rclone = !rc_logs.is_empty();
                    for msg in rc_logs {
                        self.emit_log("INFO", "Rclone", msg);
                    }
                    if did_rclone && need_sync_rclone && cfg.server.rclone_wait_seconds > 0 {
                        sleep_cancellable(
                            Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)),
                            effective_ctrl,
                        )
                        .await?;
                    }
                }

                self.emit_log(
                    "INFO",
                    "TreeSync",
                    format!(
                        "网盘 '{}' 建树窗口期捕获 {} 条并发变更，正在对 {} 个受影响任务执行本地差量对账...",
                        outcome.drive.drive_name,
                        outcome.window_change_count,
                        affected_tasks.len()
                    ),
                );

                // Pre-check mount health outside `drive_locks` so mount-guard alerts never hold `drive_locks`.
                let mut healthy_tasks = Vec::with_capacity(affected_tasks.len());
                for t in affected_tasks {
                    if let Err(e) = self.ensure_task_mount_healthy(&t, &cfg).await {
                        reconcile_all_ok = false;
                        self.emit_log(
                            "ERROR",
                            "TreeRebuildReconcile",
                            format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
                        );
                    } else {
                        healthy_tasks.push(t);
                    }
                }

                // Run deferred window commit and task reconciliation with narrow `drive_locks` sections.
                if !reconcile_all_ok {
                    if !outcome.deferred_window_changes.is_empty()
                        || outcome.pending_window_token.is_some()
                    {
                        self.emit_log(
                            "WARN",
                            "TreeRebuildReconcile",
                            format!(
                                "网盘 '{}' 建树窗口期部分任务挂载校验失败，暂缓应用窗口变更与推进游标，待下轮增量自动补齐",
                                outcome.drive.drive_name
                            ),
                        );
                    }
                    if !healthy_tasks.is_empty() {
                        let (_, mut pd_items) = self
                            .reconcile_tree_rebuild_window_with_control(
                                drive_id,
                                &outcome.drive.drive_name,
                                &outcome.token_before,
                                Vec::new(),
                                None,
                                healthy_tasks,
                                &cfg,
                                false,
                                effective_ctrl,
                            )
                            .await?;
                        pending_downstream.append(&mut pd_items);
                    }
                } else {
                    let (_, mut pd_items) = self
                        .reconcile_tree_rebuild_window_with_control(
                            drive_id,
                            &outcome.drive.drive_name,
                            &outcome.token_before,
                            outcome.deferred_window_changes,
                            outcome.pending_window_token.as_deref(),
                            healthy_tasks,
                            &cfg,
                            true,
                            effective_ctrl,
                        )
                        .await?;
                    pending_downstream.append(&mut pd_items);
                }
            } else if !outcome.deferred_window_changes.is_empty()
                || outcome.pending_window_token.is_some()
            {
                let lock = self.lock_for_drive(drive_id);
                let _guard = lock_mutex_cancellable(&lock, effective_ctrl).await?;
                let _ = self
                    .commit_deferred_window_changes_cas_locked(
                        drive_id,
                        &outcome.drive.drive_name,
                        &outcome.token_before,
                        outcome.deferred_window_changes,
                        outcome.pending_window_token.as_deref(),
                    )
                    .await?;
            }
        } else if !outcome.deferred_window_changes.is_empty()
            || outcome.pending_window_token.is_some()
        {
            let lock = self.lock_for_drive(drive_id);
            let _guard = lock_mutex_cancellable(&lock, effective_ctrl).await?;
            let _ = self
                .commit_deferred_window_changes_cas_locked(
                    drive_id,
                    &outcome.drive.drive_name,
                    &outcome.token_before,
                    outcome.deferred_window_changes,
                    outcome.pending_window_token.as_deref(),
                )
                .await?;
        }

        drop(_maint_guard);

        // Dispatch downstream Emby, webhook, and broadcast notifications OUTSIDE `drive_locks`.
        if !pending_downstream.is_empty() {
            self.dispatch_pending_downstream(pending_downstream).await;
        }

        Ok(self.db.get_drive(drive_id).await?.unwrap_or(outcome.drive))
    }

    pub(super) async fn fetch_drive_tree_pages_controlled(
        &self,
        drive: &DriveRecord,
        acc: &GoogleAccount,
        existing_job_id: Option<&str>,
        continue_calibrate: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Option<(String, Vec<CloudNode>, String, Option<ActiveJobGuard>)>> {
        let owned_job_guard = if existing_job_id.is_none() {
            let g = self.begin_job(
                "tree_pull",
                &drive.drive_id,
                &drive.drive_name,
                "全量拉取目录树",
                "正在从 Google Drive 拉取节点列表...",
            );
            if let Some(p) = parent_ctrl {
                p.link_child(&g.control());
            }
            Some(g)
        } else {
            None
        };
        let job_id = existing_job_id
            .map(|s| s.to_string())
            .or_else(|| owned_job_guard.as_ref().map(|g| g.id().to_string()))
            .unwrap_or_default();
        let ctrl = self
            .get_job_control(&job_id)
            .unwrap_or_else(|| Arc::new(JobControl::new()));
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }

        let prev_total = if drive.total_nodes > 0 {
            Some(drive.total_nodes as usize)
        } else {
            None
        };
        self.update_job_progress(
            &job_id,
            "正在从 Google Drive 拉取节点列表...",
            0,
            prev_total,
        );

        let (pool_accounts, pool_key, pool_strategy, _legacy_conc, cooldown_base) =
            self.resolve_drive_read_pool(drive, acc).await;
        let carrier_accounts = pool_accounts.iter().filter(|a| a.enabled).count().max(1);
        let carrier_projects = crate::gdrive::count_distinct_projects(&pool_accounts);
        let rec_cap =
            crate::gdrive::recommended_tree_stream_cap(carrier_accounts, carrier_projects);
        let hard_cap = crate::gdrive::hard_tree_stream_cap(carrier_accounts);
        let eff_cap = if drive.pull_stream_cap > 0 {
            drive.pull_stream_cap.clamp(1, hard_cap)
        } else {
            rec_cap
        };
        let is_manual = drive.pull_concurrency_mode == "manual";
        let is_continue_round = continue_calibrate && !is_manual && drive.pull_concurrency > 0;
        let pull_plan = if !drive.is_team_drive || drive.drive_id == "root" {
            crate::gdrive::PooledPullPlan {
                fixed_workers: 1,
                max_streams: 1,
                calibrate: false,
            }
        } else if is_manual {
            crate::gdrive::PooledPullPlan {
                fixed_workers: drive.pull_concurrency.clamp(1, eff_cap),
                max_streams: eff_cap,
                calibrate: false,
            }
        } else if is_continue_round {
            crate::gdrive::PooledPullPlan {
                fixed_workers: drive.pull_concurrency.clamp(1, eff_cap),
                max_streams: eff_cap,
                calibrate: true,
            }
        } else if drive.pull_concurrency > 0 {
            crate::gdrive::PooledPullPlan {
                fixed_workers: drive.pull_concurrency.clamp(1, eff_cap),
                max_streams: eff_cap,
                calibrate: false,
            }
        } else {
            let start_streams = if carrier_accounts <= 1 {
                2
            } else {
                (carrier_accounts / 2).clamp(4, 16)
            }
            .min(eff_cap)
            .max(1);
            crate::gdrive::PooledPullPlan {
                fixed_workers: start_streams,
                max_streams: eff_cap,
                calibrate: true,
            }
        };

        self.emit_log(
            "INFO",
            "TreeSync",
            if pull_plan.calibrate {
                format!(
                    "开始拉取网盘 '{}' ({}) 全量目录树（{}：从 {} 流起步，上限 {} 流 · 载体 {} 号 / {} 项目）...",
                    drive.drive_name,
                    drive.drive_id,
                    if is_continue_round {
                        "分轮续探校对"
                    } else {
                        "自动快速探顶校对"
                    },
                    pull_plan.fixed_workers,
                    pull_plan.max_streams,
                    carrier_accounts,
                    carrier_projects
                )
            } else if pull_plan.fixed_workers > 1 {
                format!(
                    "开始拉取网盘 '{}' ({}) 全量目录树（{} {} 流，上限 {} 流 · 载体 {} 号 / {} 项目）...",
                    drive.drive_name,
                    drive.drive_id,
                    if is_manual { "手动指定" } else { "已锁定" },
                    pull_plan.fixed_workers,
                    pull_plan.max_streams,
                    carrier_accounts,
                    carrier_projects
                )
            } else {
                format!(
                    "开始拉取网盘 '{}' ({}) 全量目录树（单流）...",
                    drive.drive_name, drive.drive_id
                )
            },
        );
        let hub = self.clone();
        let dname = drive.drive_name.clone();
        let jid_cb = job_id.clone();
        let hub_log = self.clone();
        let dname_log = drive.drive_name.clone();

        let pulled = self
            .gdrive
            .tree()
            .pull_full_drive_tree_pooled(
                acc,
                &pool_accounts,
                crate::gdrive::ShardedPullConfig {
                    pool_key,
                    drive_id: drive.drive_id.clone(),
                    is_team_drive: drive.is_team_drive,
                    strategy: pool_strategy,
                    plan: pull_plan,
                    cooldown_base_secs: cooldown_base,
                    control: Some(ctrl),
                },
                crate::gdrive::ShardedPullCallbacks {
                    on_progress: move |page, cnt, cur_workers, is_calibrating| {
                        let phase_msg = if is_calibrating && cur_workers > 1 {
                            format!(
                                "已拉取 {} 页（累计 {} 条节点 · 探顶中 {} 流）",
                                page, cnt, cur_workers
                            )
                        } else if cur_workers > 1 {
                            format!(
                                "已拉取 {} 页（累计 {} 条节点 · {} 流并发）",
                                page, cnt, cur_workers
                            )
                        } else {
                            format!("已拉取 {} 页（累计 {} 条节点）", page, cnt)
                        };
                        hub.update_job_progress(&jid_cb, phase_msg, cnt, prev_total);
                        if page == 1 || page % 25 == 0 {
                            hub.emit_log(
                                "INFO",
                                "TreeSync",
                                format!("[{}] 已拉取 {} 页（累计 {} 条节点）", dname, page, cnt),
                            );
                        }
                    },
                    on_calibration_log: move |msg| {
                        hub_log.emit_log("INFO", "TreeSync", format!("[{}] {}", dname_log, msg));
                    },
                },
            )
            .await?;

        match pulled {
            Some(res) => {
                if let Some(cal_w) = res.calibrated_workers {
                    if let Err(e) = self
                        .db
                        .save_drive_calibrated_concurrency(
                            &drive.drive_id,
                            cal_w,
                            res.calibration_finalized,
                        )
                        .await
                    {
                        self.emit_log(
                            "WARN",
                            "TreeSync",
                            format!("保存网盘 '{}' 探顶流数失败: {}", drive.drive_name, e),
                        );
                    } else if res.calibration_finalized {
                        self.emit_log(
                            "SUCCESS",
                            "TreeSync",
                            format!(
                                "[{}] 探顶校对完成：已最终锁定最优流数 {} 流（后续拉树直接满速起跑，可随时手动修改或重新校对）",
                                drive.drive_name, cal_w
                            ),
                        );
                    } else {
                        self.emit_log(
                            "SUCCESS",
                            "TreeSync",
                            format!(
                                "[{}] 本轮探顶到达 {} 流时整盘已拉完（尚未触顶，上限 {} 流）：已先按 {} 流保底生效；若对当前耗时满意可直接沿用，想继续提速可点击「继续探顶」从 {} 流起步",
                                drive.drive_name, cal_w, eff_cap, cal_w, cal_w
                            ),
                        );
                    }
                }
                Ok(Some((res.start_token, res.nodes, job_id, owned_job_guard)))
            }
            None => {
                self.emit_log(
                    "WARN",
                    "TreeSync",
                    format!(
                        "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
                        drive.drive_name
                    ),
                );
                Ok(None)
            }
        }
    }

    /// Two-phase lockless full-tree pull.
    /// Caller MUST NOT hold `self.lock_for_drive(drive_id)`.
    /// Phase 1a fetches Google Drive listing pages without holding `drive_locks`;
    /// Phase 1b fetches `[token_before -> T_win]` window changes without holding `drive_locks`
    /// BEFORE mutating SQLite (so concurrent incremental syncs never observe a half-replaced tree);
    /// Phase 2 acquires `drive_locks` ONCE (zero network I/O) to atomically commit `replace_drive_tree`
    /// and stage/commit window changes without ever regressing `start_page_token` backwards.
    /// When `maintenance_lock_held` is false, acquires `maintenance_lock_for_drive(drive_id)`
    /// so heavy maintenance jobs cannot overlap on the same drive.
    /// Callers must pass `parent_ctrl` explicitly so cooperative cancellation reaches the
    /// maintenance lock wait and page fetch loops.
    pub(super) async fn pull_drive_full_tree_two_phase_with_control(
        &self,
        drive_id: &str,
        existing_job_id: Option<&str>,
        continue_calibrate: bool,
        defer_window_token: bool,
        maintenance_lock_held: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Option<TreeRebuildOutcome>> {
        let pre_job_ctrl = existing_job_id.and_then(|jid| self.get_job_control(jid));
        if let (Some(p), Some(ctrl)) = (parent_ctrl, pre_job_ctrl.as_ref()) {
            p.link_child(ctrl);
        }
        let pre_effective_ctrl = pre_job_ctrl.as_deref().or(parent_ctrl);

        let _maint_guard = if maintenance_lock_held {
            None
        } else {
            let maint_lock = self.maintenance_lock_for_drive(drive_id);
            Some(lock_mutex_owned_cancellable(maint_lock, pre_effective_ctrl).await?)
        };

        let drive_id_owned = drive_id.to_string();
        let (drive, acc) = self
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
            .await?;
        let initial_db_token = drive.start_page_token.clone();

        // Phase 1a: Pull Google Drive listing pages WITHOUT holding `drive_locks`.
        let t0 = Instant::now();
        let Some((token_before, nodes, job_id, _owned_guard)) = self
            .fetch_drive_tree_pages_controlled(
                &drive,
                &acc,
                existing_job_id,
                continue_calibrate,
                parent_ctrl,
            )
            .await?
        else {
            return Ok(None);
        };

        // Phase 1b (unlocked) + Phase 2 (single atomic `drive_locks` SQLite commit, zero network I/O).
        // Fetching window changes BEFORE `replace_drive_tree` guarantees no concurrent incremental sync
        // can interleave between `replace_drive_tree` and window staging/commit.
        let lock = self.lock_for_drive(drive_id);
        const MAX_WINDOW_ATTEMPTS: usize = 3;
        for attempt in 0..MAX_WINDOW_ATTEMPTS {
            let job_ctrl = self.get_job_control(&job_id);
            let active_ctrl = job_ctrl.as_deref().or(parent_ctrl);
            if active_ctrl.is_some_and(|c| c.is_cancelled()) {
                self.emit_log(
                    "WARN",
                    "TreeSync",
                    format!(
                        "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
                        drive.drive_name
                    ),
                );
                return Ok(None);
            }
            let drive_id_pre = drive_id.to_string();
            let (cur_drive_pre, watch_acc) = self
                .db
                .run_blocking(move |db| {
                    let cur_drive_pre = db
                        .get_drive(&drive_id_pre)?
                        .ok_or_else(|| anyhow!("全量拉取期间网盘 '{}' 已被删除", drive_id_pre))?;
                    let cur_acc = db.get_account(&cur_drive_pre.account_id)?.ok_or_else(|| {
                        anyhow!("Google 账号 '{}' 不存在", cur_drive_pre.account_id)
                    })?;
                    let watch_acc =
                        if cur_drive_pre.effective_watch_account_id() != cur_drive_pre.account_id {
                            db.get_account(cur_drive_pre.effective_watch_account_id())?
                                .unwrap_or_else(|| cur_acc.clone())
                        } else {
                            cur_acc.clone()
                        };
                    Ok((cur_drive_pre, watch_acc))
                })
                .await?;
            let token_before_1b = cur_drive_pre.start_page_token.clone();

            // Phase 1b: Catch up any changes that occurred during the full-tree listing window OUTSIDE `drive_locks`.
            let gdrive_drive = self.gdrive.drive();
            let window_fetch_fut = gdrive_drive.fetch_incremental_changes(
                &watch_acc,
                &cur_drive_pre.drive_id,
                cur_drive_pre.is_team_drive,
                &token_before,
            );
            let window_fetch_res = if let Some(c) = active_ctrl {
                tokio::select! {
                    biased;
                    _ = c.cancelled() => {
                        self.emit_log(
                            "WARN",
                            "TreeSync",
                            format!(
                                "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
                                drive.drive_name
                            ),
                        );
                        return Ok(None);
                    }
                    res = window_fetch_fut => res,
                }
            } else {
                window_fetch_fut.await
            };

            // Acquire `drive_locks` ONCE for atomic base tree + window staging/commit.
            let _guard = lock_mutex_cancellable(&lock, active_ctrl).await?;
            if active_ctrl.is_some_and(|c| c.is_cancelled()) {
                self.emit_log(
                    "WARN",
                    "TreeSync",
                    format!(
                        "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
                        drive.drive_name
                    ),
                );
                return Ok(None);
            }

            // Re-fetch DriveRecord under `drive_locks` in case it was edited, deleted, or advanced
            // by a concurrent incremental sync during Phase 1a/1b.
            let mut latest_drive = self
                .db
                .get_drive(drive_id)
                .await?
                .ok_or_else(|| anyhow!("全量拉取期间网盘 '{}' 已被删除", drive_id))?;

            let changed_during_1b = latest_drive.start_page_token != token_before_1b;
            if changed_during_1b && attempt + 1 < MAX_WINDOW_ATTEMPTS {
                // A concurrent incremental sync advanced `start_page_token` during Phase 1b;
                // drop `drive_locks` and re-fetch Phase 1b so `T_win >= latest_drive.start_page_token`.
                drop(_guard);
                continue;
            }

            let concurrent_sync_during_pull = !latest_drive.start_page_token.is_empty()
                && latest_drive.start_page_token != initial_db_token;

            // CRITICAL data-integrity invariant:
            // Never commit `replace_drive_tree(nodes @ token_before)` with `start_page_token = T_adv > token_before`
            // unless `[token_before -> T_win >= T_adv]` is atomically applied into `gd_nodes` under THIS
            // same `drive_locks` section. If a concurrent incremental sync advanced `start_page_token`
            // during Phase 1a/1b and we do NOT have a verified `[token_before -> T_win >= T_adv]` window
            // fetch (because `changed_during_1b` exhausted retries or `window_fetch_res` failed), abort
            // WITHOUT clobbering `gd_nodes` so existing nodes and `start_page_token = T_adv` remain intact.
            if concurrent_sync_during_pull || changed_during_1b {
                if changed_during_1b {
                    let msg = format!(
                        "网盘 '{}' 并发增量同步在窗口拉取期间持续推进游标 (Token={})，为防止目录树丢失窗口变更已中止本次覆盖，原有目录树与游标保持不变",
                        latest_drive.drive_name, latest_drive.start_page_token
                    );
                    self.emit_log("WARN", "TreeSync", &msg);
                    bail!("{}", msg);
                }
                let (win_token, raw_window_changes) = match window_fetch_res {
                    Ok(pair) => pair,
                    Err(e) => {
                        let msg = format!(
                            "网盘 '{}' 并发增量同步已推进游标至 {}，但建树窗口变更补齐失败 ({})；为防止目录树丢失变更已中止本次覆盖，原有目录树与游标保持不变",
                            latest_drive.drive_name, latest_drive.start_page_token, e
                        );
                        self.emit_log("WARN", "TreeSync", &msg);
                        bail!("{}", msg);
                    }
                };

                // We have a verified `[token_before -> T_win >= T_adv]` delta fetched strictly AFTER
                // `T_adv` was committed to SQLite (`!changed_during_1b`). Commit `replace_drive_tree`
                // AND immediately apply the window changes into `gd_nodes` (`defer_window_token = false`)
                // inside this SAME `drive_locks` section so `gd_nodes` and `start_page_token` are both
                // atomically at `T_win >= T_adv` with zero unlocked gap.
                let base_commit_token = latest_drive.start_page_token.clone();
                let safe_win_token = if win_token.is_empty() || win_token == token_before {
                    base_commit_token.clone()
                } else {
                    win_token
                };

                self.update_job_progress(
                    &job_id,
                    format!(
                        "正在写入 SQLite ({} 节点) 与原子补齐窗口变更...",
                        nodes.len()
                    ),
                    nodes.len(),
                    Some(nodes.len()),
                );

                latest_drive.start_page_token = base_commit_token.clone();
                let drive_for_write = latest_drive.clone();
                self.db
                    .run_blocking_write(move |db| db.replace_drive_tree(&drive_for_write, &nodes))
                    .await?;
                self.db
                    .checkpoint_wal_best_effort(
                        "replace_drive_tree",
                        crate::db::BULK_WAL_CHECKPOINT_TIMEOUT,
                    )
                    .await;

                let mut outcome = self
                    .commit_tree_pull_window_locked(
                        latest_drive,
                        t0,
                        base_commit_token,
                        false, // MUST NOT defer: atomically apply `[token_before -> T_win]` under this `drive_locks` hold
                        Ok((safe_win_token, raw_window_changes)),
                    )
                    .await?;
                outcome.needs_reconcile = true;
                outcome.has_unresolved_delete = true;
                return Ok(Some(outcome));
            }

            // No concurrent incremental sync advanced `start_page_token` during Phase 1a/1b.
            // `gd_nodes` and `start_page_token` both start consistently at `token_before`.
            let base_commit_token = token_before.clone();

            self.update_job_progress(
                &job_id,
                format!("正在写入 SQLite ({} 节点) 与补齐窗口变更...", nodes.len()),
                nodes.len(),
                Some(nodes.len()),
            );

            latest_drive.start_page_token = base_commit_token.clone();
            let drive_for_write = latest_drive.clone();
            self.db
                .run_blocking_write(move |db| db.replace_drive_tree(&drive_for_write, &nodes))
                .await?;
            self.db
                .checkpoint_wal_best_effort(
                    "replace_drive_tree",
                    crate::db::BULK_WAL_CHECKPOINT_TIMEOUT,
                )
                .await;

            let outcome = self
                .commit_tree_pull_window_locked(
                    latest_drive,
                    t0,
                    base_commit_token,
                    defer_window_token,
                    window_fetch_res,
                )
                .await?;
            return Ok(Some(outcome));
        }
        unreachable!("pull_drive_full_tree_two_phase retry loop always returns on final attempt")
    }

    /// Caller MUST hold `self.lock_for_drive(&drive.drive_id)`.
    /// Verifies `start_page_token == token_before` (CAS) before staging or committing window changes
    /// fetched outside `drive_locks`, preventing stale window catch-up from regressing a cursor
    /// already advanced by a concurrent sync.
    pub(super) async fn commit_tree_pull_window_locked(
        &self,
        drive: DriveRecord,
        t0: Instant,
        token_before: String,
        defer_window_token: bool,
        window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
    ) -> Result<TreeRebuildOutcome> {
        let mut window_change_count = 0usize;
        let mut rclone_hints: Vec<RcloneRefreshHint> = Vec::new();
        let mut changed_paths: Vec<String> = Vec::new();
        let mut has_unresolved_delete = false;
        let mut pending_window_token: Option<String> = None;
        let mut deferred_window_changes: Vec<DriveChangeEntry> = Vec::new();

        let cur_drive = self
            .db
            .get_drive(&drive.drive_id)
            .await?
            .ok_or_else(|| anyhow!("增量追赶期间网盘 '{}' 已被删除", drive.drive_id))?;

        if cur_drive.start_page_token != token_before {
            self.emit_log(
                "INFO",
                "TreeSync",
                format!(
                    "网盘 '{}' 建树窗口期游标已被并发同步推进 ({} -> {})，跳过重复窗口提交",
                    cur_drive.drive_name, token_before, cur_drive.start_page_token
                ),
            );
        } else {
            match window_fetch_res {
                Ok((new_token, raw_window_changes)) => {
                    if !raw_window_changes.is_empty() {
                        let coalesced = Self::coalesce_raw_changes(raw_window_changes);
                        window_change_count = coalesced.len();
                        if defer_window_token {
                            // Stage read-only without mutating `gd_nodes` so `gd_nodes` and
                            // `gd_drives.start_page_token` remain consistently at `token_before`
                            // across the unlocked Rclone/mount-check gap (no split-brain).
                            let preview_input = coalesced.clone();
                            let (_overlay, hints, paths, unresolved_del) = self
                                .db
                                .run_blocking(move |db| {
                                    Self::stage_window_changes(&db, preview_input)
                                })
                                .await?;
                            rclone_hints = hints;
                            changed_paths = paths;
                            has_unresolved_delete = unresolved_del;
                            deferred_window_changes = coalesced;
                            if !new_token.is_empty() && new_token != token_before {
                                pending_window_token = Some(new_token);
                            }
                        } else {
                            let token_to_commit_owned =
                                if !new_token.is_empty() && new_token != token_before {
                                    Some(new_token.clone())
                                } else {
                                    None
                                };
                            let drive_id_owned = drive.drive_id.clone();
                            let (hints, paths, unresolved_del) = self
                                .db
                                .run_blocking_write(move |db| {
                                    Self::apply_window_changes_to_db(
                                        &db,
                                        &drive_id_owned,
                                        coalesced,
                                        token_to_commit_owned.as_deref(),
                                    )
                                })
                                .await?;
                            rclone_hints = hints;
                            changed_paths = paths;
                            has_unresolved_delete = unresolved_del;
                        }
                    } else if !new_token.is_empty() && new_token != token_before {
                        if defer_window_token {
                            pending_window_token = Some(new_token);
                        } else {
                            self.db
                                .refresh_drive_stats_and_token(&drive.drive_id, &new_token)
                                .await?;
                        }
                    }
                }
                Err(e) => {
                    self.emit_log(
                        "WARN",
                        "TreeSync",
                        format!(
                            "网盘 '{}' 建树后置游标补齐暂未成功（将在下轮增量同步追平）: {}",
                            drive.drive_name, e
                        ),
                    );
                }
            }
        }

        let updated = self
            .db
            .get_drive(&drive.drive_id)
            .await?
            .ok_or_else(|| anyhow!("保存后未找到网盘记录"))?;

        self.emit_log(
            "SUCCESS",
            "TreeSync",
            format!(
                "网盘 '{}' 目录树更新完成：{} 节点，窗口期并发变更 {} 条，耗时 {:.2}s，Token={}",
                updated.drive_name,
                updated.total_nodes,
                window_change_count,
                t0.elapsed().as_secs_f64(),
                updated.start_page_token
            ),
        );

        Ok(TreeRebuildOutcome {
            drive: updated,
            token_before,
            window_change_count,
            needs_reconcile: false,
            rclone_hints,
            changed_paths,
            has_unresolved_delete,
            pending_window_token,
            deferred_window_changes,
        })
    }

    /// Read-only staging of window changes against `db` without mutating SQLite.
    pub(super) fn stage_window_changes(
        db: &BlockingReadDb,
        coalesced: Vec<DriveChangeEntry>,
    ) -> Result<(StagedTreeOverlay, Vec<RcloneRefreshHint>, Vec<String>, bool)> {
        let mut rclone_hints = Vec::new();
        let mut changed_paths = Vec::new();
        let mut has_unresolved_delete = false;

        let mut overlay = StagedTreeOverlay::default();
        let mut alive: Vec<(DriveChangeEntry, Option<String>, bool, String, i64)> = Vec::new();
        let mut deleted: Vec<(DriveChangeEntry, Option<String>, bool)> = Vec::new();

        let coalesced_ids: Vec<&str> = coalesced.iter().map(|ch| ch.file_id.as_str()).collect();
        let mut old_snapshots = db.get_nodes_with_paths_batch(&coalesced_ids)?;

        for ch in coalesced {
            let (old_node, old_path) = match old_snapshots.remove(&ch.file_id) {
                Some((n, p)) => (Some(n), p),
                None => (None, None),
            };
            let is_dir = ch
                .node
                .as_ref()
                .map(|n| n.is_dir)
                .or_else(|| old_node.as_ref().map(|o| o.is_dir))
                .unwrap_or(false);
            let (old_md5, old_size) = old_node
                .as_ref()
                .map(|o| (o.md5_checksum.clone(), o.size))
                .unwrap_or_default();
            if ch.removed_or_trashed {
                deleted.push((ch, old_path, is_dir));
            } else {
                alive.push((ch, old_path, is_dir, old_md5, old_size));
            }
        }

        for (ch, _, _, _, _) in &alive {
            if let Some(ref node) = ch.node {
                overlay.upsert(node.clone());
            }
        }
        for (ch, old_path, is_dir, old_md5, old_size) in alive {
            let new_path = if let Some(ref node) = ch.node {
                overlay.resolve_node_path_cached(db, &node.id)?
            } else {
                None
            };
            if is_pure_attribute_touch(
                is_dir,
                old_path.as_deref(),
                new_path.as_deref(),
                &old_md5,
                old_size,
                ch.node.as_ref(),
            ) {
                continue;
            }
            if let Some(op) = old_path {
                changed_paths.push(op.clone());
                rclone_hints.push(RcloneRefreshHint {
                    path: op,
                    is_dir,
                    is_deleted: true,
                });
            }
            if let Some(np) = new_path {
                changed_paths.push(np.clone());
                rclone_hints.push(RcloneRefreshHint {
                    path: np,
                    is_dir,
                    is_deleted: false,
                });
            }
        }

        for (ch, old_path, is_dir) in deleted {
            if let Some(op) = old_path {
                changed_paths.push(op.clone());
                rclone_hints.push(RcloneRefreshHint {
                    path: op,
                    is_dir,
                    is_deleted: true,
                });
                if is_dir {
                    overlay.mark_deleted_dir(ch.file_id);
                } else {
                    overlay.mark_deleted_file(ch.file_id);
                }
            } else {
                // File vanished before full-tree paging reached it: must reconcile local disk.
                has_unresolved_delete = true;
                overlay.mark_deleted_file(ch.file_id);
            }
        }

        Ok((overlay, rclone_hints, changed_paths, has_unresolved_delete))
    }

    /// Caller MUST hold `self.lock_for_drive(drive_id)`.
    /// Compares current `gd_drives.start_page_token` against `expected_token_before`; if a
    /// concurrent incremental sync already advanced the cursor, skips applying stale deferred
    /// window changes and prevents overwriting `start_page_token` backwards.
    /// Returns `Ok(true)` if the cursor matched (and deferred changes/token were committed),
    /// or `Ok(false)` if another sync already advanced the cursor.
    pub(super) async fn commit_deferred_window_changes_cas_locked(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
    ) -> Result<bool> {
        let cur_token = self
            .db
            .get_drive(drive_id)
            .await?
            .map(|d| d.start_page_token)
            .unwrap_or_default();
        if cur_token != expected_token_before {
            self.emit_log(
                "INFO",
                "TreeRebuildReconcile",
                format!(
                    "网盘 '{}' 建树窗口期已有并发增量同步将游标推进至 {}（原基准 {}），跳过重复应用窗口变更与回退游标",
                    drive_name, cur_token, expected_token_before
                ),
            );
            return Ok(false);
        }
        if !deferred_window_changes.is_empty() || pending_window_token.is_some() {
            let drive_id_owned = drive_id.to_string();
            let wtok_owned = pending_window_token.map(|s| s.to_string());
            self.db
                .run_blocking_write(move |db| {
                    Self::apply_window_changes_to_db(
                        &db,
                        &drive_id_owned,
                        deferred_window_changes,
                        wtok_owned.as_deref(),
                    )
                })
                .await?;
        }
        Ok(true)
    }

    /// Caller MUST NOT hold `self.lock_for_drive(drive_id)`.
    /// Never exposes SQLite split-brain (`gd_nodes @ T_win` vs `start_page_token @ T_0`):
    /// 1) Builds an in-memory read-only `StagedTreeOverlay` from `deferred_window_changes`
    ///    without mutating SQLite,
    /// 2) Reconciles every healthy task against the overlay (or against live `gd_nodes` if a
    ///    concurrent incremental sync already advanced the cursor) while holding each task's
    ///    `strm_dir_locks` and keeping `drive_locks` free during disk/metadata I/O, and
    /// 3) ONLY AFTER all healthy tasks succeed, acquires `drive_locks` and atomically commits
    ///    BOTH `deferred_window_changes` AND `pending_window_token` together in a single
    ///    CAS-checked SQLite transaction.
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub(super) async fn reconcile_tree_rebuild_window(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
        healthy_tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        allow_window_commit: bool,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        self.reconcile_tree_rebuild_window_with_control(
            drive_id,
            drive_name,
            expected_token_before,
            deferred_window_changes,
            pending_window_token,
            healthy_tasks,
            cfg,
            allow_window_commit,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn reconcile_tree_rebuild_window_with_control(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
        healthy_tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        allow_window_commit: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        let (reconcile_all_ok, _reports, pending_downstream) = self
            .reconcile_tree_rebuild_window_with_reports(
                drive_id,
                drive_name,
                expected_token_before,
                deferred_window_changes,
                pending_window_token,
                healthy_tasks,
                cfg,
                allow_window_commit,
                parent_ctrl,
            )
            .await?;
        Ok((reconcile_all_ok, pending_downstream))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn reconcile_tree_rebuild_window_with_reports(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
        healthy_tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        allow_window_commit: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<(bool, Vec<SyncExecutionStats>, Vec<PendingTaskDownstream>)> {
        let lock = self.lock_for_drive(drive_id);

        // Read-only overlay of `deferred_window_changes` keeps `gd_nodes` and `start_page_token`
        // aligned across the unlocked task reconciliation pass.
        let window_overlay: Option<StagedTreeOverlay> =
            if allow_window_commit && !deferred_window_changes.is_empty() {
                let _guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let cur_token = self
                    .db
                    .get_drive(drive_id)
                    .await?
                    .map(|d| d.start_page_token)
                    .unwrap_or_default();
                if cur_token == expected_token_before {
                    let preview_input = deferred_window_changes.clone();
                    let (overlay, _, _, _) = self
                        .db
                        .run_blocking(move |db| Self::stage_window_changes(&db, preview_input))
                        .await?;
                    Some(overlay)
                } else {
                    None
                }
            } else {
                None
            };

        let mut reports: Vec<SyncExecutionStats> = Vec::with_capacity(healthy_tasks.len());
        let mut pending_downstream: Vec<PendingTaskDownstream> = Vec::new();
        let mut reconcile_all_ok = true;
        for t in healthy_tasks {
            if let Some(p) = parent_ctrl {
                if p.is_cancelled() {
                    bail!("任务已取消");
                }
            }
            let linked_job = parent_ctrl.map(|p| {
                let g = self.begin_job(
                    "task_sync",
                    &t.id,
                    &t.name,
                    "建树并发对账",
                    "正在准备扫描...",
                );
                let jid = g.id().to_string();
                let ctrl = g.control();
                p.link_child(&ctrl);
                (g, jid, ctrl)
            });
            let existing_job_arg = linked_job
                .as_ref()
                .map(|(_, jid, ctrl)| (jid.clone(), ctrl.clone()));
            match Box::pin(
                self.run_task_full_sync_body_inner(
                    t.clone(),
                    cfg.clone(),
                    SyncTriggerMode::FullTree,
                    false,
                    DuplicateStrmPolicy::Skip,
                    Some("TreeRebuildReconcile"),
                    true,
                    existing_job_arg,
                    None,
                    false,
                    window_overlay
                        .as_ref()
                        .map(|ov| (expected_token_before, ov)),
                ),
            )
            .await
            {
                Ok((rep, pd)) => {
                    if let Some(pd) = pd {
                        pending_downstream.push(pd);
                    }
                    let retryable_errs = count_retryable_apply_errors(&rep);
                    if retryable_errs > 0 {
                        reconcile_all_ok = false;
                        self.emit_log(
                            "WARN",
                            "TreeRebuildReconcile",
                            format!(
                                "任务 '{}' 建树并发对账存在 {} 项可重试错误，将暂缓推进游标",
                                rep.task_name, retryable_errs
                            ),
                        );
                    } else if rep.strm_created > 0
                        || rep.strm_deleted > 0
                        || rep.meta_downloaded > 0
                        || rep.meta_deleted_or_gc > 0
                    {
                        self.emit_log(
                            "SUCCESS",
                            "TreeRebuildReconcile",
                            format!(
                                "任务 '{}' 建树并发对账完成：+{} / -{} STRM，元数据 +{}/-{}",
                                rep.task_name,
                                rep.strm_created,
                                rep.strm_deleted,
                                rep.meta_downloaded,
                                rep.meta_deleted_or_gc
                            ),
                        );
                    }
                    reports.push(rep);
                }
                Err(e) => {
                    if parent_ctrl.map(|p| p.is_cancelled()).unwrap_or(false) {
                        return Err(e);
                    }
                    reconcile_all_ok = false;
                    self.emit_log(
                        "ERROR",
                        "TreeRebuildReconcile",
                        format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
                    );
                }
            }
        }

        // Atomic CAS commit of both `deferred_window_changes` and `pending_window_token`
        // happens when every healthy task succeeded without retryable errors, or as a
        // bounded escape hatch once consecutive deferrals on `expected_token_before` reach the cap.
        if allow_window_commit
            && (!deferred_window_changes.is_empty() || pending_window_token.is_some())
        {
            if reconcile_all_ok {
                let _guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let _ = self
                    .commit_deferred_window_changes_cas_locked(
                        drive_id,
                        drive_name,
                        expected_token_before,
                        deferred_window_changes,
                        pending_window_token,
                    )
                    .await?;
                self.clear_token_deferral(drive_id);
            } else {
                let prev_deferrals =
                    self.consecutive_token_deferral_count(drive_id, expected_token_before);
                if prev_deferrals >= MAX_CONSECUTIVE_TOKEN_DEFERRALS {
                    let _guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                    let _ = self
                        .commit_deferred_window_changes_cas_locked(
                            drive_id,
                            drive_name,
                            expected_token_before,
                            deferred_window_changes,
                            pending_window_token,
                        )
                        .await?;
                    self.clear_token_deferral(drive_id);
                    self.emit_log(
                        "ERROR",
                        "TreeRebuildReconcile",
                        format!(
                            "网盘 '{}' 建树窗口期在游标 {} 已连续暂缓 {} 次仍存在对账错误，达到暂缓上限，本次强制提交窗口变更并推进游标至 {} 以防永久阻塞",
                            drive_name,
                            expected_token_before,
                            prev_deferrals,
                            pending_window_token.unwrap_or(expected_token_before)
                        ),
                    );
                } else {
                    let deferral_count =
                        self.record_token_deferral(drive_id, expected_token_before);
                    self.emit_log(
                        "WARN",
                        "TreeRebuildReconcile",
                        format!(
                            "网盘 '{}' 建树窗口期部分任务对账失败，暂缓应用窗口变更与推进游标至 {}，待下轮增量自动补齐（游标 {} 已连续暂缓 {}/{} 次）",
                            drive_name,
                            pending_window_token.unwrap_or(expected_token_before),
                            expected_token_before,
                            deferral_count,
                            MAX_CONSECUTIVE_TOKEN_DEFERRALS
                        ),
                    );
                }
            }
        }

        Ok((reconcile_all_ok, reports, pending_downstream))
    }

    /// Reconciles all provided enabled tasks against a deferred-window tree rebuild outcome,
    /// keeping `drive_locks` free during Rclone barriers, mount checks, and task I/O, and
    /// committing `pending_window_token` only when every task passes health checks and reconciles
    /// without retryable errors. Caller should dispatch returned downstream items after releasing
    /// any maintenance locks.
    pub(super) async fn reconcile_tasks_after_tree_rebuild(
        &self,
        drive_id: &str,
        outcome: TreeRebuildOutcome,
        tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<(bool, Vec<SyncExecutionStats>, Vec<PendingTaskDownstream>)> {
        if tasks.is_empty() {
            if !outcome.deferred_window_changes.is_empty() || outcome.pending_window_token.is_some()
            {
                let lock = self.lock_for_drive(drive_id);
                let _guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let _ = self
                    .commit_deferred_window_changes_cas_locked(
                        drive_id,
                        &outcome.drive.drive_name,
                        &outcome.token_before,
                        outcome.deferred_window_changes,
                        outcome.pending_window_token.as_deref(),
                    )
                    .await?;
            }
            return Ok((true, Vec::new(), Vec::new()));
        }

        // Run Rclone barrier outside `drive_locks` before local mount reads.
        let need_sync_rclone = should_use_sync_rclone_barrier(&tasks, cfg);
        if !outcome.rclone_hints.is_empty() {
            let notify_fut = self.dispatcher.notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                &outcome.rclone_hints,
                need_sync_rclone,
            );
            let rc_logs = if let Some(c) = parent_ctrl {
                tokio::select! {
                    biased;
                    _ = c.cancelled() => bail!("任务已取消"),
                    logs = notify_fut => logs,
                }
            } else {
                notify_fut.await
            };
            let did_rclone = !rc_logs.is_empty();
            for msg in rc_logs {
                self.emit_log("INFO", "Rclone", msg);
            }
            if did_rclone && need_sync_rclone && cfg.server.rclone_wait_seconds > 0 {
                sleep_cancellable(
                    Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)),
                    parent_ctrl,
                )
                .await?;
            }
        }

        // Pre-check mount health outside `drive_locks` so mount-guard alerts never hold `drive_locks`.
        let mut all_mounts_ok = true;
        let mut healthy_tasks = Vec::with_capacity(tasks.len());
        for t in tasks {
            if let Err(e) = self.ensure_task_mount_healthy(&t, cfg).await {
                all_mounts_ok = false;
                self.emit_log(
                    "ERROR",
                    "TreeRebuildReconcile",
                    format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
                );
            } else {
                healthy_tasks.push(t);
            }
        }

        if !all_mounts_ok {
            if !outcome.deferred_window_changes.is_empty() || outcome.pending_window_token.is_some()
            {
                self.emit_log(
                    "WARN",
                    "TreeRebuildReconcile",
                    format!(
                        "网盘 '{}' 建树窗口期部分任务挂载校验失败，暂缓应用窗口变更与推进游标，待下轮增量自动补齐",
                        outcome.drive.drive_name
                    ),
                );
            }
            if healthy_tasks.is_empty() {
                return Ok((false, Vec::new(), Vec::new()));
            }
            let (_, reports, pending_downstream) = self
                .reconcile_tree_rebuild_window_with_reports(
                    drive_id,
                    &outcome.drive.drive_name,
                    &outcome.token_before,
                    Vec::new(),
                    None,
                    healthy_tasks,
                    cfg,
                    false,
                    parent_ctrl,
                )
                .await?;
            return Ok((false, reports, pending_downstream));
        }

        self.reconcile_tree_rebuild_window_with_reports(
            drive_id,
            &outcome.drive.drive_name,
            &outcome.token_before,
            outcome.deferred_window_changes,
            outcome.pending_window_token.as_deref(),
            healthy_tasks,
            cfg,
            true,
            parent_ctrl,
        )
        .await
    }

    /// Caller MUST hold `self.lock_for_drive(drive_id)`.
    /// When `allow_window_commit` is true and the drive cursor still matches `expected_token_before`,
    /// applies `deferred_window_changes` with `token_to_commit = None` first, then reconciles all
    /// `healthy_tasks` REGARDLESS of whether the CAS matched (because Phase 2 already replaced
    /// `gd_nodes` with the mid-flight listing snapshot, so a concurrent incremental sync that
    /// advanced the cursor to `T_newer >= T_win` could not emit deletes for already-absent nodes or
    /// creates for already-present nodes). Advances `start_page_token` to `pending_window_token`
    /// ONLY if `allow_window_commit && applied && reconcile_all_ok`.
    #[allow(clippy::too_many_arguments, dead_code)]
    pub(super) async fn reconcile_tree_rebuild_window_locked(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
        healthy_tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        allow_window_commit: bool,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        let applied = if allow_window_commit {
            self.commit_deferred_window_changes_cas_locked(
                drive_id,
                drive_name,
                expected_token_before,
                deferred_window_changes,
                None,
            )
            .await?
        } else {
            false
        };

        let mut pending_downstream: Vec<PendingTaskDownstream> = Vec::new();
        let mut reconcile_all_ok = true;
        for t in healthy_tasks {
            match Box::pin(self.run_task_full_sync_body_locked(
                t.clone(),
                cfg.clone(),
                SyncTriggerMode::FullTree,
                false,
                DuplicateStrmPolicy::Skip,
                Some("TreeRebuildReconcile"),
                true,
                None,
                None,
            ))
            .await
            {
                Ok((rep, pd)) => {
                    if let Some(pd) = pd {
                        pending_downstream.push(pd);
                    }
                    if rep.strm_created > 0
                        || rep.strm_deleted > 0
                        || rep.meta_downloaded > 0
                        || rep.meta_deleted_or_gc > 0
                    {
                        self.emit_log(
                            "SUCCESS",
                            "TreeRebuildReconcile",
                            format!(
                                "任务 '{}' 建树并发对账完成：+{} / -{} STRM，元数据 +{}/-{}",
                                rep.task_name,
                                rep.strm_created,
                                rep.strm_deleted,
                                rep.meta_downloaded,
                                rep.meta_deleted_or_gc
                            ),
                        );
                    }
                }
                Err(e) => {
                    reconcile_all_ok = false;
                    self.emit_log(
                        "ERROR",
                        "TreeRebuildReconcile",
                        format!("任务 '{}' 建树并发对账失败: {}", t.name, e),
                    );
                }
            }
        }

        if allow_window_commit && applied {
            if let Some(wtok) = pending_window_token {
                if reconcile_all_ok {
                    let drive_id_owned = drive_id.to_string();
                    let wtok_owned = wtok.to_string();
                    self.db
                        .run_blocking_write(move |db| {
                            db.refresh_drive_stats_and_token(&drive_id_owned, &wtok_owned)
                        })
                        .await?;
                } else {
                    self.emit_log(
                        "WARN",
                        "TreeRebuildReconcile",
                        format!(
                            "网盘 '{}' 建树窗口期部分任务对账失败，暂缓推进游标至 {}，待下轮增量自动补齐",
                            drive_name, wtok
                        ),
                    );
                }
            }
        }

        Ok((reconcile_all_ok, pending_downstream))
    }

    pub(super) fn apply_window_changes_to_db(
        db: &BlockingWriteDb,
        drive_id: &str,
        coalesced: Vec<DriveChangeEntry>,
        token_to_commit: Option<&str>,
    ) -> Result<(Vec<RcloneRefreshHint>, Vec<String>, bool)> {
        let (overlay, rclone_hints, changed_paths, has_unresolved_delete) =
            Self::stage_window_changes(db, coalesced)?;
        let ordered = overlay.ordered_upserts();
        db.commit_incremental_batch(
            drive_id,
            &ordered,
            &overlay.deleted_dir_ids,
            &overlay.deleted_file_ids,
            token_to_commit,
            &crate::db::IncrementalCommitSideEffects::default(),
        )?;

        Ok((rclone_hints, changed_paths, has_unresolved_delete))
    }

    pub(super) fn select_affected_tasks_for_window_changes(
        tasks: &[SyncTask],
        drive_name: &str,
        changed_paths: &[String],
        has_unresolved_delete: bool,
    ) -> Vec<SyncTask> {
        if has_unresolved_delete {
            return tasks.to_vec();
        }
        tasks
            .iter()
            .filter(|t| {
                let mappings = t.effective_mappings();
                mappings.iter().any(|m| {
                    let prefix = Self::normalize_monitor_prefix(drive_name, &m.cloud_path);
                    changed_paths
                        .iter()
                        .any(|cp| Self::strip_monitor_scope(cp, &prefix).is_some())
                })
            })
            .cloned()
            .collect()
    }
}
