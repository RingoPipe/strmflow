use super::super::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use super::super::security::{
    check_symlink_confined_for_data_dir, collect_allowed_local_roots, path_to_display_slash,
    resolve_allowed_target_path_with_roots_for_data_dir,
};
use super::super::types::{
    FmCompareMissingItem, FmCompareOrphanItem, FmCompareStrmReq, FmCompareStrmResp,
};
use crate::engine::SyncCoordinator;
use crate::models::{CloudNode, DriveRecord, SyncTask};
use crate::path_utils::PathLookupSet;
use crate::strm::{file_ext_lower, parse_ext_set, ScopedRootValidator};
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use walkdir::WalkDir;

async fn load_compare_context(
    coord: &SyncCoordinator,
    req: &FmCompareStrmReq,
) -> Result<(
    DriveRecord,
    String,
    Option<SyncTask>,
    Vec<(CloudNode, String)>,
)> {
    let drive_id_q = req.drive_id.trim().to_string();
    let folder_id_q = req.folder_id.trim().to_string();
    let task_id_q = req.task_id.trim().to_string();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let fid = if folder_id_q.is_empty() {
                drive.drive_id.clone()
            } else {
                folder_id_q
            };
            let cloud_path = if fid == drive.drive_id {
                format!("/{}", drive.drive_name)
            } else {
                db.resolve_node_path(&fid)?
                    .unwrap_or_else(|| format!("/{}", drive.drive_name))
            };
            let maybe_task = if !task_id_q.is_empty() {
                Some(
                    db.get_task(&task_id_q)?
                        .ok_or_else(|| anyhow!("同步任务不存在"))?,
                )
            } else {
                None
            };
            let sub = db.list_subtree_files_with_rel_path(&drive.drive_id, &fid)?;
            Ok((drive, cloud_path, maybe_task, sub))
        })
        .await
}

fn resolve_compare_target(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    cloud_path: &str,
    maybe_task: Option<SyncTask>,
    req: &FmCompareStrmReq,
) -> Result<(PathBuf, HashSet<String>, i64)> {
    if let Some(t) = maybe_task {
        let m = t.effective_mappings().into_iter().next().unwrap();
        let base_strm = SyncCoordinator::resolve_mapping_strm_root(
            Path::new(&t.strm_output_dir),
            &m.strm_sub_dir,
        );
        let monitor_prefix =
            SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
        let sub_dir =
            if let Some(rel) = SyncCoordinator::strip_monitor_scope(cloud_path, &monitor_prefix) {
                base_strm.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
            } else {
                base_strm
            };
        return Ok((
            sub_dir,
            parse_ext_set(&t.strm_exts),
            (t.min_video_size_mb as i64) * 1024 * 1024,
        ));
    }
    if req.local_strm_dir.trim().is_empty() {
        bail!("请选择关联同步任务或填写本地 STRM 目录");
    }
    let d = &coord.db.load_config()?.strm_defaults;
    Ok((
        PathBuf::from(req.local_strm_dir.trim()),
        parse_ext_set(&d.default_strm_exts),
        (d.default_min_video_size_mb as i64) * 1024 * 1024,
    ))
}

fn scan_expected_cloud_strms(
    local_strm_dir: &Path,
    data_dir: Option<&Path>,
    allowed_roots: &[PathBuf],
    sub: Vec<(CloudNode, String)>,
    strm_exts: &HashSet<String>,
    min_bytes: i64,
    cancel: &AtomicBool,
) -> Result<(PathLookupSet, Vec<FmCompareMissingItem>, usize)> {
    let mut validator = ScopedRootValidator::with_guards(
        local_strm_dir,
        Some(allowed_roots.to_vec()),
        data_dir.map(Path::to_path_buf),
    )?;
    let mut expected_rel_strms = PathLookupSet::new();
    let mut missing_local: Vec<FmCompareMissingItem> = Vec::new();
    let mut matched_count = 0usize;

    for (node, rel_path) in sub {
        check_blocking_fs_cancelled(cancel, "STRM 差异对比")?;
        if node.is_dir {
            continue;
        }
        let ext = file_ext_lower(&node.name);
        if !strm_exts.contains(&ext) || (node.size > 0 && node.size < min_bytes) {
            continue;
        }
        let sp = match validator.target_strm_path(&rel_path) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(
                    rel = %rel_path,
                    error = %e,
                    "Skipping unsafe STRM path during folder compare"
                );
                continue;
            }
        };
        let strm_rel = sp
            .strip_prefix(local_strm_dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| rel_path.clone());
        if !expected_rel_strms.insert(&strm_rel) {
            continue;
        }
        if sp.exists() {
            matched_count += 1;
        } else if missing_local.len() < 500 {
            missing_local.push(FmCompareMissingItem {
                node_id: node.id,
                rel_path,
                size: node.size,
            });
        }
    }
    Ok((expected_rel_strms, missing_local, matched_count))
}

fn scan_orphan_local_strms(
    local_strm_dir: &Path,
    data_dir: Option<&Path>,
    allowed_roots: &[PathBuf],
    expected_rel_strms: &PathLookupSet,
    cancel: &AtomicBool,
) -> Result<Vec<FmCompareOrphanItem>> {
    let mut orphan_local = Vec::new();
    if !local_strm_dir.exists() {
        return Ok(orphan_local);
    }
    for entry in WalkDir::new(local_strm_dir)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        check_blocking_fs_cancelled(cancel, "STRM 差异对比")?;
        let p = entry.path();
        if check_symlink_confined_for_data_dir(data_dir, p, allowed_roots).is_err()
            || !entry.file_type().is_file()
            || file_ext_lower(&entry.file_name().to_string_lossy()) != ".strm"
        {
            continue;
        }
        if let Ok(rel) = p.strip_prefix(local_strm_dir) {
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            if !expected_rel_strms.contains(&rel_s) && orphan_local.len() < 500 {
                orphan_local.push(FmCompareOrphanItem {
                    local_path: p.to_string_lossy().replace('\\', "/"),
                    rel_path: rel_s,
                });
            }
        }
    }
    Ok(orphan_local)
}

pub async fn compare_cloud_vs_local_strm(
    coord: &SyncCoordinator,
    req: &FmCompareStrmReq,
) -> Result<FmCompareStrmResp> {
    let (drive, cloud_path, maybe_task, sub) = load_compare_context(coord, req).await?;
    let (local_strm_dir, strm_exts, min_bytes) =
        resolve_compare_target(coord, &drive, &cloud_path, maybe_task, req)?;

    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "STRM 差异对比",
        move |cancel| {
            check_blocking_fs_cancelled(&cancel, "STRM 差异对比")?;
            let local_strm_dir = resolve_allowed_target_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                &local_strm_dir.to_string_lossy(),
                &allowed_roots,
            )?;
            let (expected_rel_strms, missing_local, matched_count) = scan_expected_cloud_strms(
                &local_strm_dir,
                data_dir.as_deref(),
                &allowed_roots,
                sub,
                &strm_exts,
                min_bytes,
                &cancel,
            )?;
            let orphan_local = scan_orphan_local_strms(
                &local_strm_dir,
                data_dir.as_deref(),
                &allowed_roots,
                &expected_rel_strms,
                &cancel,
            )?;
            Ok(FmCompareStrmResp {
                cloud_path,
                local_strm_dir: path_to_display_slash(&local_strm_dir),
                matched_count,
                missing_local,
                orphan_local,
            })
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path_utils::PathLookupMode;

    #[test]
    fn test_scan_orphan_local_strms_case_modes_and_display_preservation() {
        let tmp = tempfile::tempdir().unwrap();
        let strm_root = crate::path_utils::canonicalize_clean(tmp.path()).unwrap();
        let show_dir = strm_root.join("movies").join("sci-fi");
        std::fs::create_dir_all(&show_dir).unwrap();

        let live_strm = show_dir.join("Dune.strm");
        let trailing_strm = show_dir.join("Arrival.strm");
        let orphan_strm = show_dir.join("TrueOrphan_DisplayCase.strm");
        std::fs::write(&live_strm, b"/mnt/Dune.mkv").unwrap();
        std::fs::write(&trailing_strm, b"/mnt/Arrival.mkv").unwrap();
        std::fs::write(&orphan_strm, b"/mnt/TrueOrphan.mkv").unwrap();

        let allowed_roots = vec![strm_root.clone()];
        let cancel = AtomicBool::new(false);

        // Windows mode matches case mismatches, verbatim-prefixed keys, and trailing dots/spaces.
        let mut win_expected = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
        win_expected.insert(r"\\?\Movies\Sci-Fi\dune.strm");
        win_expected.insert("Movies. /Sci-Fi/arrival.strm ");
        let win_orphans =
            scan_orphan_local_strms(&strm_root, None, &allowed_roots, &win_expected, &cancel)
                .unwrap();
        assert_eq!(win_orphans.len(), 1);
        assert_eq!(
            win_orphans[0].rel_path,
            "movies/sci-fi/TrueOrphan_DisplayCase.strm"
        );
        assert_eq!(
            win_orphans[0].local_path,
            orphan_strm.to_string_lossy().replace('\\', "/")
        );

        // macOS mode matches case mismatches and verbatim prefixes, but not trailing dots/spaces.
        let mut mac_expected = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
        mac_expected.insert("Movies/Sci-Fi/dune.strm");
        mac_expected.insert("Movies. /Sci-Fi/arrival.strm ");
        let mac_orphans =
            scan_orphan_local_strms(&strm_root, None, &allowed_roots, &mac_expected, &cancel)
                .unwrap();
        let mac_rel_paths: HashSet<&str> =
            mac_orphans.iter().map(|i| i.rel_path.as_str()).collect();
        assert_eq!(
            mac_rel_paths,
            [
                "movies/sci-fi/Arrival.strm",
                "movies/sci-fi/TrueOrphan_DisplayCase.strm",
            ]
            .into_iter()
            .collect()
        );

        // Linux/Unix mode keeps strict case sensitivity so case-mismatched paths are reported.
        let mut unix_expected = PathLookupSet::with_mode(PathLookupMode::CaseSensitive);
        unix_expected.insert("Movies/Sci-Fi/dune.strm");
        unix_expected.insert("Movies. /Sci-Fi/arrival.strm ");
        let unix_orphans =
            scan_orphan_local_strms(&strm_root, None, &allowed_roots, &unix_expected, &cancel)
                .unwrap();
        assert_eq!(unix_orphans.len(), 3);
    }
}
