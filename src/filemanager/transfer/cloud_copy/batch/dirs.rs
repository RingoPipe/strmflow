use super::super::folder::copy_cloud_folder_recursive_with_pool;
use super::{BatchDestinationState, CopyJob};
use crate::engine::SyncCoordinator;
use crate::filemanager::transfer::cloud::CloudTransferContext;
use crate::filemanager::types::FmOpResult;

pub(super) async fn copy_top_level_dirs(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    dir_jobs: Vec<CopyJob>,
    state: &mut BatchDestinationState,
    out: &mut FmOpResult,
) {
    let has_trash_pool = ctx.src_trash_pool.is_some();

    for (dir_node, old_p) in dir_jobs {
        match copy_cloud_folder_recursive_with_pool(
            coord,
            &ctx.dst_write_pool,
            &dir_node,
            &ctx.dst_fid,
        )
        .await
        {
            Ok((copied_cnt, new_root)) => {
                state.dst_resolve_ids.push(new_root.id.clone());
                state.dst_targets.push(new_root);
                state.dst_mutated_count += copied_cnt;
                let success_msg = format!("已复制目录 {} ({} 项)", dir_node.name, copied_cnt);
                state.record_copy_success(dir_node, old_p, success_msg, has_trash_pool, out);
            }
            Err(err) => {
                state.dst_mutated_count += err.mutated_count;
                out.failed += 1;
                let rollback_note = match (err.new_root, err.rolled_back) {
                    (Some(_), true) => "（已回滚部分目标目录）",
                    (Some(new_root), false) => {
                        coord.emit_log(
                            "WARN",
                            "FileManagerTransfer",
                            format!(
                                "复制目录 '{}' 中断且未能回滚目标目录 {}，已记录 {} 项变更用于同步追平",
                                dir_node.name, new_root.id, err.mutated_count
                            ),
                        );
                        state.dst_resolve_ids.push(new_root.id.clone());
                        state.dst_targets.push(new_root);
                        "（部分目标目录未能回滚，将尝试同步追平）"
                    }
                    (None, _) => "",
                };
                out.errors.push(format!(
                    "复制目录 '{}' 失败{}: {}",
                    dir_node.name, rollback_note, err.error
                ));
            }
        }
    }
}
