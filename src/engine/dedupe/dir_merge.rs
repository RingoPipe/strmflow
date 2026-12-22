use super::super::SyncCoordinator;
use super::file_exec::acquire_permit_cancellable;
use super::state::{
    is_dedupe_cancelled, DedupeGraphState, DedupePoolConfig, DedupeRunCtx, DirMergeTarget,
    DirMergeWork, MovedChild,
};
use crate::gdrive::PoolCallCtx;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

pub(super) fn run_dedupe_merge_dirs_dry_run(
    control: Option<&JobControl>,
    state: &mut DedupeGraphState,
) {
    let mut work = state.init_dir_merge_work();
    let mut passes = 0usize;
    while passes < 20_000 {
        if is_dedupe_cancelled(control) {
            break;
        }
        let Some((_depth, ppath, name, pid)) = work.worklist.pop_first() else {
            break;
        };
        let mut ids: Vec<String> = match work.dir_groups.get(&(pid.clone(), name.clone())) {
            Some(set) if set.len() > 1 => set
                .iter()
                .filter(|id| !state.failed_dirs.contains(*id) && state.nodes_map.contains_key(*id))
                .cloned()
                .collect(),
            _ => continue,
        };
        if ids.len() <= 1 {
            continue;
        }
        passes += 1;

        let group_path = format!("{}/{}", ppath.trim_end_matches('/'), name);
        state.sort_dir_merge_candidates(&mut ids);

        let primary_id = ids[0].clone();
        let secondary_ids: Vec<String> = ids[1..].to_vec();
        let mut merged_any_secondary = false;
        let target = DirMergeTarget {
            pid: &pid,
            name: &name,
            group_path: &group_path,
            primary_id: &primary_id,
        };

        for sec_id in secondary_ids {
            if is_dedupe_cancelled(control) {
                break;
            }
            let sec_children: Vec<CloudNode> = state
                .children_by_parent
                .get(&sec_id)
                .map(|cids| {
                    cids.iter()
                        .filter_map(|cid| state.nodes_map.get(cid).cloned())
                        .collect()
                })
                .unwrap_or_default();

            for child in sec_children {
                let child_path = format!("{}/{}", target.group_path, child.name);
                state.apply_moved_child(
                    MovedChild {
                        id: child.id,
                        name: child.name,
                        is_dir: child.is_dir,
                        path: child_path,
                    },
                    &sec_id,
                    target.primary_id,
                    &mut work,
                );
            }

            state.finalize_merged_secondary_dir(&target, sec_id, &mut work);
            merged_any_secondary = true;
        }

        if merged_any_secondary {
            state.report.dirs_merged += 1;
            state.rclone_hints.push(RcloneRefreshHint {
                path: group_path.clone(),
                is_dir: true,
                is_deleted: false,
            });
            state.push_action(
                "merge_dir",
                group_path,
                primary_id,
                "同名目录已整合为主目录".to_string(),
            );
        }
    }
}

pub(super) async fn run_dedupe_merge_dirs(
    coord: &SyncCoordinator,
    ctx: &DedupeRunCtx<'_>,
    mut state: DedupeGraphState,
) -> Result<DedupeGraphState> {
    if is_dedupe_cancelled(ctx.control) {
        return Ok(state);
    }
    let (mut state, mut work) = tokio::task::spawn_blocking(move || {
        let work = state.init_dir_merge_work();
        (state, work)
    })
    .await
    .map_err(|e| anyhow::anyhow!("扫描重复目录分组异常: {}", e))?;

    let mut passes = 0usize;
    while passes < 20_000 {
        let Some((_depth, ppath, name, pid)) = work.worklist.pop_first() else {
            break;
        };
        let mut ids: Vec<String> = match work.dir_groups.get(&(pid.clone(), name.clone())) {
            Some(set) if set.len() > 1 => set
                .iter()
                .filter(|id| !state.failed_dirs.contains(*id) && state.nodes_map.contains_key(*id))
                .cloned()
                .collect(),
            _ => continue,
        };
        if ids.len() <= 1 {
            continue;
        }
        passes += 1;

        if is_dedupe_cancelled(ctx.control) {
            break;
        }
        if let Some(ctrl) = ctx.control {
            if ctrl.wait_if_paused_or_cancelled().await {
                break;
            }
        }

        let group_path = format!("{}/{}", ppath.trim_end_matches('/'), name);
        state.sort_dir_merge_candidates(&mut ids);

        let primary_id = ids[0].clone();
        let secondary_ids: Vec<String> = ids[1..].to_vec();
        let mut merged_any_secondary = false;
        let target = DirMergeTarget {
            pid: &pid,
            name: &name,
            group_path: &group_path,
            primary_id: &primary_id,
        };

        for sec_id in secondary_ids {
            if merge_single_secondary_dir(coord, ctx, &target, sec_id, &mut work, &mut state)
                .await?
            {
                merged_any_secondary = true;
            }
        }

        if merged_any_secondary {
            state.report.dirs_merged += 1;
            state.rclone_hints.push(RcloneRefreshHint {
                path: group_path.clone(),
                is_dir: true,
                is_deleted: false,
            });
            state.push_action(
                "merge_dir",
                group_path,
                primary_id,
                "同名目录已整合为主目录".to_string(),
            );
        }
    }
    Ok(state)
}

async fn merge_single_secondary_dir(
    coord: &SyncCoordinator,
    ctx: &DedupeRunCtx<'_>,
    target: &DirMergeTarget<'_>,
    sec_id: String,
    work: &mut DirMergeWork,
    state: &mut DedupeGraphState,
) -> Result<bool> {
    let sec_children: Vec<CloudNode> = state
        .children_by_parent
        .get(&sec_id)
        .map(|cids| {
            cids.iter()
                .filter_map(|cid| state.nodes_map.get(cid).cloned())
                .collect()
        })
        .unwrap_or_default();

    let all_moved_ok = if !sec_children.is_empty() {
        move_secondary_dir_children_live(coord, ctx, target, &sec_id, sec_children, work, state)
            .await?
    } else {
        true
    };

    if !all_moved_ok {
        state.failed_dirs.insert(sec_id.clone());
        if let Some(g) = work
            .dir_groups
            .get_mut(&(target.pid.to_string(), target.name.to_string()))
        {
            g.remove(&sec_id);
        }
        return Ok(false);
    }

    if !verify_and_trash_secondary_dir(
        coord,
        ctx.drive,
        ctx.pool,
        target.group_path,
        &sec_id,
        state,
    )
    .await
    {
        state.failed_dirs.insert(sec_id.clone());
        if let Some(g) = work
            .dir_groups
            .get_mut(&(target.pid.to_string(), target.name.to_string()))
        {
            g.remove(&sec_id);
        }
        return Ok(false);
    }

    state.finalize_merged_secondary_dir(target, sec_id, work);
    Ok(true)
}

async fn move_secondary_dir_children_live(
    coord: &SyncCoordinator,
    ctx: &DedupeRunCtx<'_>,
    target: &DirMergeTarget<'_>,
    sec_id: &str,
    sec_children: Vec<CloudNode>,
    work: &mut DirMergeWork,
    state: &mut DedupeGraphState,
) -> Result<bool> {
    let mut all_moved_ok = true;
    let sem = Arc::new(Semaphore::new(ctx.pool.eff_conc.min(sec_children.len())));
    let mut join_set = JoinSet::new();
    let apply_result =
        |res: Result<(String, String, bool, String, Result<()>), tokio::task::JoinError>,
         state: &mut DedupeGraphState,
         work: &mut DirMergeWork,
         all_moved_ok: &mut bool| {
            let (cid, child_name, child_is_dir, child_path, res) = match res {
                Ok(val) => val,
                Err(join_err) => {
                    crate::metrics::record_join_error("dedupe_worker", join_err, Some(coord));
                    *all_moved_ok = false;
                    return;
                }
            };
            match res {
                Ok(()) => {
                    state.apply_moved_child(
                        MovedChild {
                            id: cid,
                            name: child_name,
                            is_dir: child_is_dir,
                            path: child_path,
                        },
                        sec_id,
                        target.primary_id,
                        work,
                    );
                }
                Err(e) => {
                    *all_moved_ok = false;
                    state.report.errors.push(format!(
                        "移动子节点 '{}' ({}) 到主目录 {} 失败: {}",
                        child_path, cid, target.primary_id, e
                    ));
                }
            }
        };

    for child in sec_children {
        while let Some(res) = join_set.try_join_next() {
            apply_result(res, state, work, &mut all_moved_ok);
        }
        let Some(permit) = acquire_permit_cancellable(&sem, ctx.control).await? else {
            all_moved_ok = false;
            break;
        };
        let hub = coord.gdrive.clone();
        let w_accts = ctx.pool.write_accts.clone();
        let w_pk = ctx.pool.write_pkey.clone();
        let w_strat = ctx.pool.write_strat;
        let w_cd = ctx.pool.write_cd;
        let did = ctx.drive.drive_id.clone();
        let s_id = sec_id.to_string();
        let p_id = target.primary_id.to_string();
        let gp = target.group_path.to_string();
        let child_is_dir = child.is_dir;
        let child_name = child.name.clone();
        join_set.spawn(async move {
            let _permit = permit;
            let child_path = format!("{}/{}", gp, child_name);
            let res = hub
                .pool()
                .move_file_parent_pooled(
                    PoolCallCtx {
                        candidates: &w_accts,
                        pool_key: &w_pk,
                        strategy: w_strat,
                        cooldown_base_secs: w_cd,
                    },
                    &did,
                    &child.id,
                    &s_id,
                    &p_id,
                )
                .await;
            (child.id, child_name, child_is_dir, child_path, res)
        });
    }
    while let Some(res) = join_set.join_next().await {
        apply_result(res, state, work, &mut all_moved_ok);
    }
    Ok(all_moved_ok)
}

async fn verify_and_trash_secondary_dir(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    pool: &DedupePoolConfig,
    group_path: &str,
    sec_id: &str,
    state: &mut DedupeGraphState,
) -> bool {
    match coord
        .gdrive
        .pool()
        .has_any_live_child_pooled(
            PoolCallCtx {
                candidates: &pool.read_accts,
                pool_key: &pool.read_pkey,
                strategy: pool.read_strat,
                cooldown_base_secs: pool.read_cd,
            },
            &drive.drive_id,
            drive.is_team_drive,
            sec_id,
        )
        .await
    {
        Ok(true) => {
            state.report.errors.push(format!(
                "跳过回收重复目录 '{}' ({})：云端实查仍有未同步子项，请先增量同步后再重试",
                group_path, sec_id
            ));
            return false;
        }
        Ok(false) => {}
        Err(e) => {
            state.report.errors.push(format!(
                "校验重复目录 '{}' ({}) 云端内容失败: {}",
                group_path, sec_id, e
            ));
            return false;
        }
    }

    if let Err(e) = coord
        .gdrive
        .pool()
        .trash_file_pooled(
            &pool.write_accts,
            &pool.write_pkey,
            pool.write_strat,
            pool.write_cd,
            &drive.drive_id,
            sec_id,
        )
        .await
    {
        state.report.errors.push(format!(
            "回收已搬空的重复目录 '{}' ({}) 失败: {}",
            group_path, sec_id, e
        ));
        return false;
    }
    true
}
