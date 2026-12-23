use super::super::state::{
    is_dedupe_cancelled, DedupeGraphState, DedupeRunCtx, DirMergeTarget, DirMergeWork,
};
use super::helpers::{
    active_group_ids, collect_secondary_children, mark_secondary_dir_failed,
    record_dir_merge_success, MAX_DIR_MERGE_PASSES,
};
use super::transfer::{move_secondary_dir_children_live, verify_and_trash_secondary_dir};
use crate::engine::SyncCoordinator;
use anyhow::Result;

pub(in crate::engine::dedupe) async fn run_dedupe_merge_dirs(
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
    while passes < MAX_DIR_MERGE_PASSES {
        let Some((_depth, ppath, name, pid)) = work.worklist.pop_first() else {
            break;
        };
        let mut ids = active_group_ids(&work, &state, &pid, &name);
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
            record_dir_merge_success(&mut state, group_path, primary_id);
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
    let sec_children = collect_secondary_children(state, &sec_id);

    let all_moved_ok = if !sec_children.is_empty() {
        move_secondary_dir_children_live(coord, ctx, target, &sec_id, sec_children, work, state)
            .await?
    } else {
        true
    };

    if !all_moved_ok {
        mark_secondary_dir_failed(state, work, target, &sec_id);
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
        mark_secondary_dir_failed(state, work, target, &sec_id);
        return Ok(false);
    }

    state.finalize_merged_secondary_dir(target, sec_id, work);
    Ok(true)
}
