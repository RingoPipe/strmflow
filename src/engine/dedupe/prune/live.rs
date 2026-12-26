use super::super::file_exec::acquire_permit_cancellable;
use super::super::state::{is_dedupe_cancelled, DedupeGraphState, DedupePoolConfig};
use super::MAX_PRUNE_PASSES;
use crate::engine::SyncCoordinator;
use crate::gdrive::PoolCallCtx;
use crate::job_control::JobControl;
use crate::models::DriveRecord;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

pub(in crate::engine::dedupe) async fn run_dedupe_prune_empty_dirs(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    pool: &DedupePoolConfig,
    control: Option<&JobControl>,
    mut state: DedupeGraphState,
) -> Result<DedupeGraphState> {
    if is_dedupe_cancelled(control) {
        return Ok(state);
    }
    let (mut state, mut empty_by_depth) = tokio::task::spawn_blocking(move || {
        let empty_by_depth = state.init_empty_dirs_by_depth();
        (state, empty_by_depth)
    })
    .await
    .map_err(|e| anyhow::anyhow!("扫描空目录列表异常: {}", e))?;

    for _pass in 0..MAX_PRUNE_PASSES {
        if is_dedupe_cancelled(control) {
            break;
        }
        let Some((_max_depth, layer_set)) = empty_by_depth.pop_last() else {
            break;
        };
        if layer_set.is_empty() {
            continue;
        }
        let layer: Vec<(String, String)> = layer_set.into_iter().collect();

        prune_empty_dir_layer_live(
            coord,
            drive,
            pool,
            control,
            layer,
            &mut empty_by_depth,
            &mut state,
        )
        .await?;
    }
    Ok(state)
}

async fn prune_empty_dir_layer_live(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    pool: &DedupePoolConfig,
    control: Option<&JobControl>,
    layer: Vec<(String, String)>,
    empty_by_depth: &mut BTreeMap<usize, BTreeSet<(String, String)>>,
    state: &mut DedupeGraphState,
) -> Result<()> {
    let sem = Arc::new(Semaphore::new(pool.eff_conc.min(layer.len()).max(1)));
    let mut join_set = JoinSet::new();
    let apply_result =
        |res: Result<(String, String, Result<(), String>), tokio::task::JoinError>,
         state: &mut DedupeGraphState,
         empty_by_depth: &mut BTreeMap<usize, BTreeSet<(String, String)>>| {
            let (did, dpath, res) = match res {
                Ok(val) => val,
                Err(join_err) => {
                    state
                        .report
                        .errors
                        .push(format!("回收空目录工作线程异常: {}", join_err));
                    crate::metrics::record_join_error("dedupe_worker", join_err, Some(coord));
                    return;
                }
            };
            match res {
                Ok(()) => {
                    state.apply_pruned_empty_dir(did, dpath, empty_by_depth);
                }
                Err(reason) => {
                    state.failed_dirs.insert(did.clone());
                    state
                        .report
                        .errors
                        .push(format!("跳过回收空目录 '{}' ({})：{}", dpath, did, reason));
                }
            }
        };

    let r_pk_shared: Arc<str> = Arc::from(pool.read_pkey.as_str());
    let w_pk_shared: Arc<str> = Arc::from(pool.write_pkey.as_str());
    let drv_id_shared: Arc<str> = Arc::from(drive.drive_id.as_str());

    for (dpath, did) in layer {
        while let Some(res) = join_set.try_join_next() {
            apply_result(res, state, empty_by_depth);
        }
        let Some(permit) = acquire_permit_cancellable(&sem, control).await? else {
            break;
        };
        let hub = coord.gdrive.clone();
        let r_accts = pool.read_accts.clone();
        let r_pk = Arc::clone(&r_pk_shared);
        let r_strat = pool.read_strat;
        let r_cd = pool.read_cd;
        let w_accts = pool.write_accts.clone();
        let w_pk = Arc::clone(&w_pk_shared);
        let w_strat = pool.write_strat;
        let w_cd = pool.write_cd;
        let drv_id = Arc::clone(&drv_id_shared);
        let is_td = drive.is_team_drive;
        join_set.spawn(async move {
            let _permit = permit;
            let res = match hub
                .pool()
                .has_any_live_child_pooled(
                    PoolCallCtx {
                        candidates: &r_accts,
                        pool_key: &r_pk,
                        strategy: r_strat,
                        cooldown_base_secs: r_cd,
                    },
                    &drv_id,
                    is_td,
                    &did,
                )
                .await
            {
                Ok(true) => Err("云端实查存在未同步子项".to_string()),
                Ok(false) => hub
                    .pool()
                    .trash_file_pooled(&w_accts, &w_pk, w_strat, w_cd, &drv_id, &did)
                    .await
                    .map_err(|e| format!("回收失败: {}", e)),
                Err(e) => Err(format!("校验云端内容失败: {}", e)),
            };
            (did, dpath, res)
        });
    }
    while let Some(res) = join_set.join_next().await {
        apply_result(res, state, empty_by_depth);
    }
    Ok(())
}
