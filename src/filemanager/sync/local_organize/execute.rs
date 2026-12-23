use super::cleanup::{clean_empty_directories, clean_orphan_meta_files, clean_zero_byte_files};
use super::scan::index_local_media_tree;
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::security::{
    collect_allowed_local_roots, is_protected_system_path, path_to_display_slash,
    resolve_allowed_existing_path_with_roots_for_data_dir, ACCESS_DENIED_PREFIX,
};
use crate::filemanager::types::{FmLocalOrganizeReq, FmLocalOrganizeResp};
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub async fn organize_local_dir(
    coord: &SyncCoordinator,
    req: &FmLocalOrganizeReq,
) -> Result<FmLocalOrganizeResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let root_path = req.root_path.clone();
    let dry_run = req.dry_run;
    let clean_zero_files = req.clean_zero_files;
    let clean_orphan_metas = req.clean_orphan_metas;
    let clean_empty_dirs = req.clean_empty_dirs;

    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "本地目录整理",
        move |cancel| {
            check_blocking_fs_cancelled(&cancel, "本地目录整理")?;
            let root = resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                root_path.trim(),
                &allowed_roots,
            )?;
            if is_protected_system_path(&root) {
                bail!("{}禁止对系统根目录执行整理", ACCESS_DENIED_PREFIX);
            }
            if !root.is_dir() {
                bail!("本地目录 '{}' 不是目录", root_path);
            }

            let mut resp = FmLocalOrganizeResp {
                root_path: path_to_display_slash(&root),
                dry_run,
                empty_dirs: 0,
                orphan_metas: 0,
                zero_files: 0,
                deleted_total: 0,
                items: Vec::new(),
                errors: Vec::new(),
            };

            let index = index_local_media_tree(
                &root,
                data_dir.as_deref(),
                &allowed_roots,
                &mut resp.errors,
                &cancel,
            )?;
            let mut deleted_paths: HashSet<PathBuf> = HashSet::new();

            if clean_zero_files {
                clean_zero_byte_files(
                    &index.all_files,
                    dry_run,
                    &mut deleted_paths,
                    &mut resp,
                    &cancel,
                )?;
            }
            if clean_orphan_metas {
                clean_orphan_meta_files(&index, dry_run, &mut deleted_paths, &mut resp, &cancel)?;
            }
            if clean_empty_dirs {
                clean_empty_directories(
                    index.all_dirs,
                    dry_run,
                    &mut deleted_paths,
                    &mut resp,
                    &cancel,
                )?;
            }

            Ok(resp)
        },
    )
    .await
}
