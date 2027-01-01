use super::helpers::{build_local_breadcrumbs, read_strm_first_line};
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::rename::classify_media_kind;
use crate::filemanager::security::{
    canonicalize_clean, collect_allowed_local_roots, path_to_display_slash,
    resolve_allowed_existing_path_with_roots_for_data_dir, LocalConfinementContext,
    ACCESS_DENIED_PREFIX,
};
use crate::filemanager::types::{FmEntry, FmListQuery, FmListResp};
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::UNIX_EPOCH;

fn resolve_local_list_target(
    data_dir: Option<&Path>,
    req_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    if !req_path.trim().is_empty() {
        return resolve_allowed_existing_path_with_roots_for_data_dir(
            data_dir,
            req_path.trim(),
            allowed_roots,
        );
    }
    let media_canon = canonicalize_clean(Path::new("/Media")).ok();
    if let Some(mc) = media_canon.filter(|m| allowed_roots.iter().any(|r| r == m)) {
        return Ok(mc);
    }
    if let Some(first) = allowed_roots.first() {
        return Ok(first.clone());
    }
    bail!("{}未配置任何允许访问的本地根目录", ACCESS_DENIED_PREFIX)
}

fn build_local_dir_entry(
    confinement: &LocalConfinementContext,
    ent: &std::fs::DirEntry,
    cur_norm: &str,
) -> Option<FmEntry> {
    let p = ent.path();
    let file_type = ent.file_type().ok()?;
    // Never expose or follow symlinks that resolve outside allowed roots or into data_dir
    if file_type.is_symlink() {
        if confinement.check_symlink_target(&p).is_err() {
            return None;
        }
    } else if !confinement.is_canonical_path_allowed(&p) {
        return None;
    }
    let name = ent.file_name().to_string_lossy().to_string();
    let meta = ent.metadata().ok();
    let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    let size = if is_dir {
        0
    } else {
        meta.as_ref()
            .map(|m| i64::try_from(m.len()).unwrap_or(i64::MAX))
            .unwrap_or(0)
    };
    let modified_time = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (ext, media_kind) = classify_media_kind(&name, is_dir);
    let strm_target = if media_kind == "strm" {
        read_strm_first_line(&p)
    } else {
        None
    };
    let full_s = path_to_display_slash(&p);
    Some(FmEntry {
        id: full_s.clone(),
        name,
        path: full_s,
        parent_id: cur_norm.to_string(),
        is_dir,
        size,
        modified_time,
        ext,
        media_kind,
        strm_target,
    })
}

pub(super) fn list_local_directory_blocking(
    data_dir: Option<&Path>,
    req_path: &str,
    allowed_roots: Vec<PathBuf>,
    cancel: &AtomicBool,
) -> Result<FmListResp> {
    check_blocking_fs_cancelled(cancel, "本地目录浏览")?;
    let target = resolve_local_list_target(data_dir, req_path, &allowed_roots)?;
    if !target.is_dir() {
        bail!("'{}' 不是目录", path_to_display_slash(&target));
    }
    let confinement = LocalConfinementContext::new(data_dir, allowed_roots);
    let cur_norm = path_to_display_slash(&target);
    let mut entries = Vec::new();
    for rd in std::fs::read_dir(&target)? {
        check_blocking_fs_cancelled(cancel, "本地目录浏览")?;
        let Ok(ent) = rd else { continue };
        if let Some(item) = build_local_dir_entry(&confinement, &ent, &cur_norm) {
            entries.push(item);
        }
    }
    check_blocking_fs_cancelled(cancel, "本地目录浏览")?;
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    Ok(FmListResp {
        medium: "local".into(),
        drive_id: String::new(),
        current_id: cur_norm.clone(),
        current_path: cur_norm,
        source: "local".into(),
        read_only: false,
        account_name: String::new(),
        account_email: String::new(),
        pool_name: String::new(),
        pool_size: 0,
        pool_projects: 0,
        read_stream_summary: String::new(),
        write_stream_summary: String::new(),
        breadcrumbs: build_local_breadcrumbs(&target),
        entries,
    })
}

pub(in crate::filemanager::browse) async fn list_local_directory(
    coord: &SyncCoordinator,
    q: &FmListQuery,
) -> Result<FmListResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let req_path = q.path.clone();
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Interactive,
        "本地目录浏览",
        move |cancel| {
            list_local_directory_blocking(data_dir.as_deref(), &req_path, allowed_roots, &cancel)
        },
    )
    .await
}
