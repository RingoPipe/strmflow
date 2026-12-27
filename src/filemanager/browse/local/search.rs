use super::helpers::read_strm_first_line;
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::rename::classify_media_kind;
use crate::filemanager::security::{
    collect_allowed_local_roots, path_to_display_slash,
    resolve_allowed_existing_path_with_roots_for_data_dir, LocalConfinementContext,
};
use crate::filemanager::types::{FmEntry, FmSearchQuery, FmSearchResp};
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::UNIX_EPOCH;
use walkdir::{DirEntry, WalkDir};

fn matches_search_kind(kind: &str, is_dir: bool, media_kind: &str, ext: &str) -> bool {
    match kind {
        "dir" => is_dir,
        "video" => media_kind == "video",
        "strm" => media_kind == "strm",
        "subtitle" => media_kind == "subtitle",
        "image" => media_kind == "image",
        "meta" => matches!(ext, ".nfo" | ".xml" | ".json" | ".txt"),
        _ => true,
    }
}

fn build_local_search_entry(
    entry: &DirEntry,
    kw_low: &str,
    kind: &str,
    confinement: &LocalConfinementContext,
) -> Option<FmEntry> {
    let p = entry.path();
    let name = entry.file_name().to_string_lossy().to_string();
    if !name.to_lowercase().contains(kw_low) {
        return None;
    }
    let file_type = entry.file_type();
    let is_dir = file_type.is_dir();
    let (ext, media_kind) = classify_media_kind(&name, is_dir);
    if !matches_search_kind(kind, is_dir, &media_kind, ext.as_str()) {
        return None;
    }
    if file_type.is_symlink() && confinement.check_symlink_target(p).is_err() {
        return None;
    }
    let meta = entry.metadata().ok();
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
    let full_s = path_to_display_slash(p);
    let parent_s = p.parent().map(path_to_display_slash).unwrap_or_default();
    let strm_target = if media_kind == "strm" {
        read_strm_first_line(p)
    } else {
        None
    };
    Some(FmEntry {
        id: full_s.clone(),
        name,
        path: full_s,
        parent_id: parent_s,
        is_dir,
        size,
        modified_time,
        ext,
        media_kind,
        strm_target,
    })
}

pub(super) fn search_local_files_blocking(
    data_dir: Option<&Path>,
    root_path: &str,
    kw_owned: String,
    kind: &str,
    limit: usize,
    allowed_roots: Vec<PathBuf>,
    cancel: &AtomicBool,
) -> Result<FmSearchResp> {
    check_blocking_fs_cancelled(cancel, "本地文件搜索")?;
    let root = resolve_allowed_existing_path_with_roots_for_data_dir(
        data_dir,
        root_path.trim(),
        &allowed_roots,
    )?;
    if !root.is_dir() {
        bail!("搜索根目录 '{}' 不是目录", root_path);
    }
    let confinement = LocalConfinementContext::new(data_dir, allowed_roots);
    let kw_low = kw_owned.to_lowercase();
    let mut entries = Vec::new();
    let mut scanned = 0usize;
    let mut truncated = false;
    let walker = WalkDir::new(&root)
        .follow_links(false)
        .max_depth(12)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_type().is_symlink() {
                return true;
            }
            confinement.is_canonical_path_allowed(entry.path())
        });
    for entry in walker.flatten() {
        check_blocking_fs_cancelled(cancel, "本地文件搜索")?;
        if entry.depth() == 0 {
            continue;
        }
        scanned += 1;
        if scanned > 40_000 {
            truncated = true;
            break;
        }
        if let Some(item) = build_local_search_entry(&entry, &kw_low, kind, &confinement) {
            entries.push(item);
            if entries.len() >= limit {
                truncated = true;
                break;
            }
        }
    }
    Ok(FmSearchResp {
        medium: "local".into(),
        query: kw_owned,
        truncated,
        entries,
    })
}

pub(in crate::filemanager::browse) async fn search_local_files(
    coord: &SyncCoordinator,
    q: &FmSearchQuery,
    kw: &str,
    limit: usize,
) -> Result<FmSearchResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let root_path = q.root_path.clone();
    let kw_owned = kw.to_string();
    let kind = q.kind.clone();
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "本地文件搜索",
        move |cancel| {
            search_local_files_blocking(
                data_dir.as_deref(),
                &root_path,
                kw_owned,
                kind.as_str(),
                limit,
                allowed_roots,
                &cancel,
            )
        },
    )
    .await
}
