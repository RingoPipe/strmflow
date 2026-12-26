use super::super::file_exec::acquire_permit_cancellable;
use super::super::state::{
    DedupeGraphState, DedupePoolConfig, DedupeRunCtx, DirMergeTarget, DirMergeWork, MovedChild,
};
use crate::engine::SyncCoordinator;
use crate::gdrive::PoolCallCtx;
use crate::models::{CloudNode, DriveRecord};
use anyhow::Result;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

pub(super) async fn move_secondary_dir_children_live(
    coord: &SyncCoordinator,
    ctx: &DedupeRunCtx<'_>,
    target: &DirMergeTarget<'_>,
    sec_id: &str,
    sec_children: Vec<CloudNode>,
    work: &mut DirMergeWork,
    state: &mut DedupeGraphState,
) -> Result<bool> {
    let mut all_moved_ok = true;
    let sem = Arc::new(Semaphore::new(
        ctx.pool.eff_conc.min(sec_children.len()).max(1),
    ));
    let mut join_set = JoinSet::new();
    let apply_result =
        |res: Result<(String, String, bool, String, Result<()>), tokio::task::JoinError>,
         state: &mut DedupeGraphState,
         work: &mut DirMergeWork,
         all_moved_ok: &mut bool| {
            let (cid, child_name, child_is_dir, child_path, res) = match res {
                Ok(val) => val,
                Err(join_err) => {
                    state.report.errors.push(format!(
                        "移动重复目录 '{}' 子项工作线程异常: {}",
                        target.group_path, join_err
                    ));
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

    let w_pk_shared: Arc<str> = Arc::from(ctx.pool.write_pkey.as_str());
    let did_shared: Arc<str> = Arc::from(ctx.drive.drive_id.as_str());
    let sec_id_shared: Arc<str> = Arc::from(sec_id);
    let primary_id_shared: Arc<str> = Arc::from(target.primary_id);
    let group_path_shared: Arc<str> = Arc::from(target.group_path);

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
        let w_pk = Arc::clone(&w_pk_shared);
        let w_strat = ctx.pool.write_strat;
        let w_cd = ctx.pool.write_cd;
        let did = Arc::clone(&did_shared);
        let s_id = Arc::clone(&sec_id_shared);
        let p_id = Arc::clone(&primary_id_shared);
        let gp = Arc::clone(&group_path_shared);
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

pub(super) async fn verify_and_trash_secondary_dir(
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
