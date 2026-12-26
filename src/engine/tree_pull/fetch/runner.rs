use super::plan::{build_pooled_pull_plan, init_tree_pull_job_control};
use super::telemetry::{
    format_pull_progress_phase, format_pull_start_log, persist_calibrated_concurrency,
};
use crate::cloud_source::{
    CloudSourceProvider, GoogleDrivePullParams, OpenListCachedTree, TreePullRequest,
};
use crate::engine::lifecycle::ActiveJobGuard;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{CloudNode, CloudProviderType, DriveRecord, GoogleAccount};
use anyhow::{anyhow, Result};
use std::sync::Arc;

pub(in crate::engine::tree_pull) async fn fetch_drive_tree_pages_controlled(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    acc: Option<&GoogleAccount>,
    existing_job_id: Option<&str>,
    continue_calibrate: bool,
    parent_ctrl: Option<&JobControl>,
) -> Result<Option<(String, Vec<CloudNode>, String, Option<ActiveJobGuard>)>> {
    let (owned_job_guard, job_id, ctrl) =
        init_tree_pull_job_control(coord, drive, existing_job_id, parent_ctrl);

    let prev_total = (drive.total_nodes > 0).then_some(drive.total_nodes as usize);
    let provider_label = match drive.provider_type {
        CloudProviderType::GoogleDrive => "Google Drive",
        CloudProviderType::OpenList => "OpenList",
    };
    coord.update_job_progress(
        &job_id,
        format!("正在从 {} 拉取节点列表...", provider_label),
        0,
        prev_total,
    );

    let hub = coord.clone();
    let dname = drive.drive_name.clone();
    let jid_cb = job_id.clone();
    let hub_log = coord.clone();
    let dname_log = drive.drive_name.clone();

    let on_progress = Arc::new(
        move |page: usize, cnt: usize, cur_workers: usize, is_calibrating: bool| {
            let phase_msg = format_pull_progress_phase(page, cnt, cur_workers, is_calibrating);
            hub.update_job_progress(&jid_cb, phase_msg, cnt, prev_total);
            if page == 1 || page.is_multiple_of(25) {
                hub.emit_log(
                    "INFO",
                    "TreeSync",
                    format!("[{}] 已拉取 {} 页（累计 {} 条节点）", dname, page, cnt),
                );
            }
        },
    );
    let on_log = Arc::new(move |msg: String| {
        hub_log.emit_log("INFO", "TreeSync", format!("[{}] {}", dname_log, msg));
    });

    let (pulled, eff_cap) = match drive.provider_type {
        CloudProviderType::GoogleDrive => {
            let acc = acc.ok_or_else(|| anyhow!("Google 账号 '{}' 不存在", drive.account_id))?;
            let (pool_accounts, pool_key, pool_strategy, _legacy_conc, cooldown_base) =
                coord.resolve_drive_read_pool(drive, acc).await;
            let carrier_accounts = pool_accounts.iter().filter(|a| a.enabled).count().max(1);
            let carrier_projects = crate::gdrive::count_distinct_projects(&pool_accounts);
            let (pull_plan, eff_cap, is_manual, is_continue_round) = build_pooled_pull_plan(
                drive,
                carrier_accounts,
                carrier_projects,
                continue_calibrate,
            );

            coord.emit_log(
                "INFO",
                "TreeSync",
                format_pull_start_log(
                    drive,
                    &pull_plan,
                    carrier_accounts,
                    carrier_projects,
                    is_manual,
                    is_continue_round,
                ),
            );

            let provider = coord.gdrive_provider();
            let res = provider
                .pull_tree(TreePullRequest {
                    drive,
                    control: Some(ctrl),
                    on_progress: Some(on_progress),
                    on_log: Some(on_log),
                    gdrive_params: Some(GoogleDrivePullParams {
                        primary_account: acc.clone(),
                        pool_accounts,
                        pool_key,
                        strategy: pool_strategy,
                        plan: pull_plan,
                        cooldown_base_secs: cooldown_base,
                    }),
                    openlist_cached_tree: None,
                })
                .await?;
            (res, Some(eff_cap))
        }
        CloudProviderType::OpenList => {
            let cfg = drive.parse_openlist_config()?;
            coord.emit_log(
                "INFO",
                "TreeSync",
                format!(
                    "开始从 OpenList 拉取网盘 '{}' 目录树 (root='{}', QPS={:.2}, jitter={}..={}ms, max_depth={}, prune={})",
                    drive.drive_name,
                    cfg.normalized_root_path(),
                    cfg.qps_limit,
                    cfg.jitter_min_ms,
                    cfg.jitter_max_ms,
                    cfg.max_depth,
                    cfg.prune_unchanged_dirs && !cfg.force_refresh
                ),
            );
            let cached_tree =
                if cfg.prune_unchanged_dirs && !cfg.force_refresh && drive.total_nodes > 0 {
                    let did = drive.drive_id.clone();
                    let existing = coord
                        .db
                        .run_blocking(move |db| db.list_all_drive_nodes(&did))
                        .await
                        .unwrap_or_default();
                    Some(OpenListCachedTree::from_nodes(existing))
                } else {
                    None
                };
            let provider = coord.openlist_provider();
            let res = provider
                .pull_tree(TreePullRequest {
                    drive,
                    control: Some(ctrl),
                    on_progress: Some(on_progress),
                    on_log: Some(on_log),
                    gdrive_params: None,
                    openlist_cached_tree: cached_tree,
                })
                .await?;
            (res, None)
        }
    };

    match pulled {
        Some(res) => {
            if let (Some(cal_w), Some(eff_cap)) = (res.calibrated_workers, eff_cap) {
                persist_calibrated_concurrency(
                    coord,
                    drive,
                    cal_w,
                    res.calibration_finalized,
                    eff_cap,
                )
                .await;
            }
            Ok(Some((res.start_token, res.nodes, job_id, owned_job_guard)))
        }
        None => {
            coord.emit_log(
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
