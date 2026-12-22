use super::helpers::{
    deduplicate_entry_path, sanitize_archive_base_name, sanitize_entry_rel_path, should_use_zip64,
};
use super::tar::build_tar_virtual_layout;
use super::{
    ArchiveSourceEntry, FmArchiveFormat, PreparedArchivePlan, MAX_ARCHIVE_FILES,
    MAX_ARCHIVE_FOLDERS,
};
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::security::{
    collect_allowed_local_roots, is_direct_symlink, resolve_allowed_existing_path_with_roots,
};
use crate::filemanager::types::FmDownloadArchiveReq;
use crate::filemanager::{ensure_cloud_node_belongs_to_drive, validate_cloud_id};
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::{anyhow, bail, Result};
use std::collections::{HashSet, VecDeque};
use std::path::{Component, Path};
use std::sync::Arc;
use walkdir::WalkDir;

type CloudArchiveCollection = (
    DriveRecord,
    GoogleAccount,
    Vec<ArchiveSourceEntry>,
    u64,
    String,
);

pub async fn prepare_archive_plan(
    coord: &SyncCoordinator,
    req: &FmDownloadArchiveReq,
) -> Result<PreparedArchivePlan> {
    if req.item_ids.is_empty() {
        bail!("请先选择至少一个文件或文件夹");
    }
    let format = FmArchiveFormat::parse(&req.format)?;
    let (entries, total_bytes, first_label, cloud_ctx) = if req.medium == "local" {
        let (entries, sum_bytes, first_name) =
            collect_local_archive_entries(coord, req.item_ids.clone()).await?;
        (entries, sum_bytes, first_name, None)
    } else {
        let (drive, acc, cloud_entries, sum_bytes, first_name) = collect_cloud_archive_entries(
            coord,
            req.drive_id.trim().to_string(),
            req.item_ids.clone(),
        )
        .await?;
        (cloud_entries, sum_bytes, first_name, Some((drive, acc)))
    };

    if entries.is_empty() {
        bail!("所选项目中没有可下载的文件（空目录无法打包）");
    }
    let use_zip64 = matches!(format, FmArchiveFormat::Zip | FmArchiveFormat::ZipStore)
        && should_use_zip64(&entries);
    let created_mtime = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let base_name = req
        .archive_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(sanitize_archive_base_name)
        .unwrap_or_else(|| {
            if req.item_ids.len() == 1 {
                sanitize_archive_base_name(&first_label)
            } else {
                format!(
                    "{}_等{}项",
                    sanitize_archive_base_name(&first_label),
                    req.item_ids.len()
                )
            }
        });
    let filename = format!("{}.{}", base_name, format.ext());
    let tar_layout = if format == FmArchiveFormat::Tar {
        Some(Arc::new(build_tar_virtual_layout(&entries, created_mtime)))
    } else {
        None
    };

    Ok(PreparedArchivePlan {
        filename,
        format,
        file_count: entries.len(),
        total_bytes,
        use_zip64,
        created_mtime,
        cloud_ctx,
        entries,
        tar_layout,
    })
}

async fn collect_local_archive_entries(
    coord: &SyncCoordinator,
    item_ids: Vec<String>,
) -> Result<(Vec<ArchiveSourceEntry>, u64, String)> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "扫描本地打包文件",
        move |cancel| -> Result<(Vec<ArchiveSourceEntry>, u64, String)> {
            let mut out: Vec<ArchiveSourceEntry> = Vec::new();
            let mut used: HashSet<String> = HashSet::new();
            let mut sum_bytes: u64 = 0;
            let mut first_name = String::new();

            for raw_id in &item_ids {
                check_blocking_fs_cancelled(&cancel, "扫描本地打包文件")?;
                let target = resolve_allowed_existing_path_with_roots(
                    &coord_c,
                    raw_id.trim(),
                    &allowed_roots,
                )?;
                let base_name = target
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "item".to_string());
                if first_name.is_empty() {
                    first_name = base_name.clone();
                }

                if target.is_file() {
                    if out.len() >= MAX_ARCHIVE_FILES {
                        bail!("单次打包文件数超过上限（{} 个）", MAX_ARCHIVE_FILES);
                    }
                    let size = target.metadata().map(|m| m.len()).unwrap_or(0);
                    let rel =
                        deduplicate_entry_path(sanitize_entry_rel_path(&base_name), &mut used);
                    sum_bytes = sum_bytes.saturating_add(size);
                    out.push(ArchiveSourceEntry::Local {
                        archive_path: rel,
                        disk_path: target,
                        size,
                    });
                } else if target.is_dir() {
                    let mut visited_dirs: usize = 0;
                    for entry in WalkDir::new(&target)
                        .follow_links(false)
                        .into_iter()
                        .flatten()
                    {
                        check_blocking_fs_cancelled(&cancel, "扫描本地打包文件")?;
                        let p = entry.path();
                        if is_direct_symlink(p) {
                            continue;
                        }
                        if entry.file_type().is_dir() {
                            visited_dirs += 1;
                            if visited_dirs > MAX_ARCHIVE_FOLDERS {
                                bail!("单次打包目录数超过上限（{} 个）", MAX_ARCHIVE_FOLDERS);
                            }
                            continue;
                        }
                        if !entry.file_type().is_file() {
                            continue;
                        }
                        if out.len() >= MAX_ARCHIVE_FILES {
                            bail!("单次打包文件数超过上限（{} 个）", MAX_ARCHIVE_FILES);
                        }
                        let rel_sub = p.strip_prefix(&target).unwrap_or(p);
                        let rel_joined = Path::new(&base_name).join(rel_sub);
                        let rel_clean = rel_joined
                            .components()
                            .filter_map(|c| match c {
                                Component::Normal(s) => Some(s.to_string_lossy().to_string()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join("/");
                        let rel =
                            deduplicate_entry_path(sanitize_entry_rel_path(&rel_clean), &mut used);
                        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        sum_bytes = sum_bytes.saturating_add(size);
                        out.push(ArchiveSourceEntry::Local {
                            archive_path: rel,
                            disk_path: p.to_path_buf(),
                            size,
                        });
                    }
                }
            }
            Ok((out, sum_bytes, first_name))
        },
    )
    .await
}

async fn collect_cloud_archive_entries(
    coord: &SyncCoordinator,
    drive_id_q: String,
    item_ids: Vec<String>,
) -> Result<CloudArchiveCollection> {
    let mut used_paths: HashSet<String> = HashSet::new();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;

            let mut out: Vec<ArchiveSourceEntry> = Vec::new();
            let mut sum_bytes: u64 = 0;
            let mut first_name = String::new();

            for raw_id in &item_ids {
                let clean_id = validate_cloud_id(raw_id, "云端节点 ID")?;
                let root_node = db
                    .get_node(&clean_id)?
                    .ok_or_else(|| anyhow!("云端节点 '{}' 不存在", clean_id))?;
                ensure_cloud_node_belongs_to_drive(&root_node, &drive.drive_id)?;
                if first_name.is_empty() {
                    first_name = root_node.name.clone();
                }

                if !root_node.is_dir {
                    if out.len() >= MAX_ARCHIVE_FILES {
                        bail!("单次打包文件数超过上限（{} 个）", MAX_ARCHIVE_FILES);
                    }
                    let rel = deduplicate_entry_path(
                        sanitize_entry_rel_path(&root_node.name),
                        &mut used_paths,
                    );
                    let sz = root_node.size.max(0) as u64;
                    sum_bytes = sum_bytes.saturating_add(sz);
                    out.push(ArchiveSourceEntry::Cloud {
                        archive_path: rel,
                        node_id: root_node.id,
                        size: sz,
                    });
                } else {
                    let mut queue: VecDeque<(String, String)> = VecDeque::new();
                    let mut visited_folders: HashSet<String> = HashSet::new();
                    visited_folders.insert(root_node.id.clone());
                    queue.push_back((root_node.id.clone(), root_node.name.clone()));
                    while let Some((folder_id, rel_prefix)) = queue.pop_front() {
                        let children =
                            db.list_direct_children_alive(&drive.drive_id, &folder_id)?;
                        for child in children {
                            let child_rel = format!("{}/{}", rel_prefix, child.name);
                            if child.is_dir {
                                if visited_folders.len() >= MAX_ARCHIVE_FOLDERS {
                                    bail!("单次打包目录数超过上限（{} 个）", MAX_ARCHIVE_FOLDERS);
                                }
                                if visited_folders.insert(child.id.clone()) {
                                    queue.push_back((child.id, child_rel));
                                }
                            } else {
                                if out.len() >= MAX_ARCHIVE_FILES {
                                    bail!("单次打包文件数超过上限（{} 个）", MAX_ARCHIVE_FILES);
                                }
                                let rel = deduplicate_entry_path(
                                    sanitize_entry_rel_path(&child_rel),
                                    &mut used_paths,
                                );
                                let sz = child.size.max(0) as u64;
                                sum_bytes = sum_bytes.saturating_add(sz);
                                out.push(ArchiveSourceEntry::Cloud {
                                    archive_path: rel,
                                    node_id: child.id,
                                    size: sz,
                                });
                            }
                        }
                    }
                }
            }
            Ok((drive, acc, out, sum_bytes, first_name))
        })
        .await
}
