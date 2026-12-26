use super::super::outcome::record_target_exists_conflict;
use super::super::resolve::{
    check_local_transfer_conflict, plan_local_transfers, LocalTargetConflict,
};
use super::item_ops::{execute_local_copy_item, execute_local_move_item};
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::security::{
    collect_allowed_local_roots, resolve_allowed_existing_path_with_roots,
};
use crate::filemanager::types::{FmOpResult, FmTransferReq};
use anyhow::{bail, Result};

pub(in crate::filemanager::transfer) async fn transfer_local_to_local(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let dst_path = req.dst_path.clone();
    let item_ids = req.item_ids.clone();
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "本地传输",
        move |cancel| -> Result<FmOpResult> {
            check_blocking_fs_cancelled(&cancel, "本地传输")?;
            let dst_dir = resolve_allowed_existing_path_with_roots(
                &coord_c,
                dst_path.trim(),
                &allowed_roots,
            )?;
            if !dst_dir.is_dir() {
                bail!("目标本地目录 '{}' 不是目录", dst_path);
            }
            // Upfront validate every source and target path before mutating anything
            let plan = plan_local_transfers(
                &coord_c,
                &dst_dir,
                &item_ids,
                is_move,
                &allowed_roots,
                &cancel,
            )?;

            for item in plan {
                check_blocking_fs_cancelled(&cancel, "本地传输")?;
                match check_local_transfer_conflict(&item) {
                    LocalTargetConflict::SamePath => continue,
                    LocalTargetConflict::AlreadyExists => {
                        record_target_exists_conflict(&mut out, &item.fname);
                        continue;
                    }
                    LocalTargetConflict::Ready => {}
                }
                let src_is_dir =
                    std::fs::symlink_metadata(crate::path_utils::to_windows_io_path(&item.src))
                        .map(|m| m.is_dir())
                        .unwrap_or(false);
                if is_move {
                    execute_local_move_item(
                        &coord_c,
                        &item,
                        src_is_dir,
                        &allowed_roots,
                        &mut out,
                        &cancel,
                    );
                } else {
                    execute_local_copy_item(&coord_c, &item, &allowed_roots, &mut out, &cancel);
                }
                check_blocking_fs_cancelled(&cancel, "本地传输")?;
            }
            Ok(out)
        },
    )
    .await
}
