use super::super::helpers::{deduplicate_entry_path, sanitize_entry_rel_path};
use super::super::{ArchiveSourceEntry, MAX_ARCHIVE_FILES, MAX_ARCHIVE_FOLDERS};
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::security::{
    collect_allowed_local_roots, is_direct_symlink, resolve_allowed_existing_path_with_roots,
    LocalConfinementContext,
};
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::path::{Component, Path};
use walkdir::WalkDir;

pub(super) async fn collect_local_archive_entries(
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
            let confinement =
                LocalConfinementContext::new(coord_c.db.data_dir(), allowed_roots.clone());
            let mut out: Vec<ArchiveSourceEntry> = Vec::new();
            let mut used: HashSet<String> = HashSet::new();
            let mut sum_bytes: u64 = 0;
            let mut first_name = String::new();
            let mut visited_dirs: usize = 0;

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
                    let walker = WalkDir::new(&target)
                        .follow_links(false)
                        .into_iter()
                        .filter_entry(|entry| {
                            if entry.depth() == 0 {
                                return true;
                            }
                            if entry.file_type().is_symlink() {
                                return false;
                            }
                            confinement.is_canonical_path_allowed(entry.path())
                        });
                    for entry in walker.flatten() {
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
                        let rel_clean = build_local_walk_rel_path(&base_name, &target, p);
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

fn build_local_walk_rel_path(base_name: &str, target: &Path, entry_path: &Path) -> String {
    let rel_sub = entry_path.strip_prefix(target).unwrap_or(entry_path);
    let rel_joined = Path::new(base_name).join(rel_sub);
    let mut out = String::new();
    for comp in rel_joined.components() {
        if let Component::Normal(s) = comp {
            if !out.is_empty() {
                out.push('/');
            }
            out.push_str(&s.to_string_lossy());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::build_local_walk_rel_path;
    use std::path::PathBuf;

    #[test]
    fn build_local_walk_rel_path_normalizes_nested_subpaths() {
        let target = PathBuf::from("media").join("shows");
        let entry = target.join("season1").join("ep01.mkv");
        assert_eq!(
            build_local_walk_rel_path("shows", &target, &entry),
            "shows/season1/ep01.mkv"
        );
    }

    #[test]
    fn build_local_walk_rel_path_handles_non_matching_prefix() {
        let target = PathBuf::from("media").join("shows");
        let entry = PathBuf::from("other").join("ep02.mkv");
        assert_eq!(
            build_local_walk_rel_path("shows", &target, &entry),
            "shows/other/ep02.mkv"
        );
    }
}
