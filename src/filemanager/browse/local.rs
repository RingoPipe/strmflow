use super::super::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs, run_blocking_fs_cancellable, BlockingFsTier,
};
use super::super::rename::classify_media_kind;
use super::super::security::{
    canonicalize_clean, collect_allowed_local_roots, path_to_display_slash,
    resolve_allowed_existing_path_with_roots_for_data_dir, LocalConfinementContext,
    ACCESS_DENIED_PREFIX,
};
use super::super::types::{
    FmBreadcrumb, FmEntry, FmListQuery, FmListResp, FmSearchQuery, FmSearchResp, FmStorageMedium,
};
use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, SyncTask};
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::UNIX_EPOCH;
use walkdir::{DirEntry, WalkDir};

const MAX_STRM_PREVIEW_BYTES: u64 = 4096;

fn push_local_medium(
    media: &mut Vec<FmStorageMedium>,
    seen_local: &mut HashSet<String>,
    id: String,
    group: &str,
    label: String,
    path_s: String,
    removable: bool,
) {
    let norm = path_s.trim().trim_end_matches(['/', '\\']).to_string();
    let norm = if norm.is_empty() && path_s.trim().starts_with('/') {
        "/".to_string()
    } else {
        norm
    };
    if norm.is_empty() || !seen_local.insert(norm.clone()) {
        return;
    }
    let exists = Path::new(&norm).exists();
    media.push(FmStorageMedium {
        id,
        medium: "local".into(),
        group: group.into(),
        label,
        subtitle: if exists {
            norm.clone()
        } else {
            format!("{} (目录暂不存在)", norm)
        },
        root_path: norm,
        drive_id: String::new(),
        read_only: false,
        removable,
        exists,
        account_name: String::new(),
        account_email: String::new(),
        pool_name: String::new(),
        pool_size: 0,
        pool_projects: 0,
        read_stream_summary: String::new(),
        write_stream_summary: String::new(),
    });
}

pub(super) async fn collect_local_storage_media(
    coord: &SyncCoordinator,
    cfg: AppConfig,
    tasks: Vec<SyncTask>,
) -> Result<Vec<FmStorageMedium>> {
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "探测本地存储介质",
        move || {
            let mut media: Vec<FmStorageMedium> = Vec::new();
            let mut seen_local: HashSet<String> = HashSet::new();

            for r in &cfg.file_manager_roots {
                push_local_medium(
                    &mut media,
                    &mut seen_local,
                    r.id.clone(),
                    "local",
                    r.name.clone(),
                    r.path.clone(),
                    true,
                );
            }

            if Path::new("/Media").exists() {
                push_local_medium(
                    &mut media,
                    &mut seen_local,
                    "auto-media".into(),
                    "local",
                    "媒体根目录 (/Media)".into(),
                    "/Media".into(),
                    false,
                );
            }

            for t in &tasks {
                if !t.strm_output_dir.trim().is_empty() {
                    push_local_medium(
                        &mut media,
                        &mut seen_local,
                        format!("task-strm-{}", t.id),
                        "local",
                        format!("STRM · {}", t.name),
                        t.strm_output_dir.clone(),
                        false,
                    );
                }
                if !t.local_mount_root.trim().is_empty() {
                    push_local_medium(
                        &mut media,
                        &mut seen_local,
                        format!("task-mnt-{}", t.id),
                        "mount",
                        format!("挂载 · {}", t.name),
                        t.local_mount_root.clone(),
                        false,
                    );
                }
            }

            if !cfg.strm_defaults.default_strm_output_root.trim().is_empty() {
                push_local_medium(
                    &mut media,
                    &mut seen_local,
                    "default-strm".into(),
                    "local",
                    "默认 STRM 输出目录".into(),
                    cfg.strm_defaults.default_strm_output_root.clone(),
                    false,
                );
            }

            Ok(media)
        },
    )
    .await
}

pub(in crate::filemanager) fn build_local_breadcrumbs(dir: &Path) -> Vec<FmBreadcrumb> {
    let mut crumbs = Vec::new();
    let s = path_to_display_slash(dir);
    match crate::path_utils::classify_slash_path_root(&s) {
        crate::path_utils::SlashPathRoot::Unc { root, rest, .. } => {
            crumbs.push(FmBreadcrumb {
                id: root.into(),
                name: root.into(),
                path: root.into(),
            });
            let mut acc = root.to_string();
            for seg in rest.split('/').filter(|x| !x.is_empty()) {
                acc.push('/');
                acc.push_str(seg);
                crumbs.push(FmBreadcrumb {
                    id: acc.clone(),
                    name: seg.to_string(),
                    path: acc.clone(),
                });
            }
        }
        crate::path_utils::SlashPathRoot::Posix { rest } => {
            crumbs.push(FmBreadcrumb {
                id: "/".into(),
                name: "/".into(),
                path: "/".into(),
            });
            let mut acc = String::new();
            for seg in rest.split('/').filter(|x| !x.is_empty()) {
                acc.push('/');
                acc.push_str(seg);
                crumbs.push(FmBreadcrumb {
                    id: acc.clone(),
                    name: seg.to_string(),
                    path: acc.clone(),
                });
            }
        }
        crate::path_utils::SlashPathRoot::WindowsDrive { drive, rest } => {
            let root = format!("{}/", drive);
            crumbs.push(FmBreadcrumb {
                id: root.clone(),
                name: drive.to_string(),
                path: root,
            });
            let mut acc = drive.to_string();
            for seg in rest.split('/').filter(|x| !x.is_empty()) {
                acc.push('/');
                acc.push_str(seg);
                crumbs.push(FmBreadcrumb {
                    id: acc.clone(),
                    name: seg.to_string(),
                    path: acc.clone(),
                });
            }
        }
        crate::path_utils::SlashPathRoot::WindowsDriveRelative { .. }
        | crate::path_utils::SlashPathRoot::Relative { .. } => {
            let mut acc = String::new();
            for (i, seg) in s.split('/').filter(|x| !x.is_empty()).enumerate() {
                if i == 0 {
                    acc = format!("{}/", seg);
                } else {
                    acc = format!("{}/{}", acc.trim_end_matches('/'), seg);
                }
                crumbs.push(FmBreadcrumb {
                    id: acc.clone(),
                    name: seg.to_string(),
                    path: acc.clone(),
                });
            }
        }
    }
    crumbs
}

fn read_strm_first_line(p: &Path) -> Option<String> {
    let file = std::fs::File::open(p).ok()?;
    let mut reader = BufReader::with_capacity(
        MAX_STRM_PREVIEW_BYTES as usize,
        file.take(MAX_STRM_PREVIEW_BYTES),
    );
    let mut buf = Vec::new();
    let bytes_read = reader.read_until(b'\n', &mut buf).ok()?;
    if bytes_read == 0 {
        return None;
    }
    let text = match std::str::from_utf8(&buf) {
        Ok(s) => s,
        Err(err) if bytes_read == MAX_STRM_PREVIEW_BYTES as usize && err.error_len().is_none() => {
            std::str::from_utf8(&buf[..err.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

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
    ent: std::fs::DirEntry,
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
        meta.as_ref().map(|m| m.len() as i64).unwrap_or(0)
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

fn list_local_directory_blocking(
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
        if let Some(item) = build_local_dir_entry(&confinement, ent, &cur_norm) {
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

pub(super) async fn list_local_directory(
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
        meta.as_ref().map(|m| m.len() as i64).unwrap_or(0)
    };
    let modified_time = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let full_s = p.to_string_lossy().replace('\\', "/");
    let parent_s = p
        .parent()
        .map(|x| x.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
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

fn search_local_files_blocking(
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

pub(super) async fn search_local_files(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_read_strm_first_line_normal_and_bounded() {
        let tmp = tempfile::tempdir().unwrap();

        let normal = tmp.path().join("normal.strm");
        std::fs::write(&normal, "  https://example.com/movie.mkv  \nsecond-line\n").unwrap();
        assert_eq!(
            read_strm_first_line(&normal).as_deref(),
            Some("https://example.com/movie.mkv")
        );

        let crlf = tmp.path().join("crlf.strm");
        std::fs::write(&crlf, "https://example.com/ep01.mkv\r\nignored\r\n").unwrap();
        assert_eq!(
            read_strm_first_line(&crlf).as_deref(),
            Some("https://example.com/ep01.mkv")
        );

        let empty = tmp.path().join("empty.strm");
        std::fs::write(&empty, "").unwrap();
        assert_eq!(read_strm_first_line(&empty), None);

        let blank_first = tmp.path().join("blank_first.strm");
        std::fs::write(&blank_first, "   \nhttps://example.com/second.mkv\n").unwrap();
        assert_eq!(read_strm_first_line(&blank_first), None);

        // Multi-megabyte file without newline must be capped at MAX_STRM_PREVIEW_BYTES
        let huge = tmp.path().join("huge.strm");
        let huge_payload = "a".repeat(2 * 1024 * 1024);
        std::fs::write(&huge, &huge_payload).unwrap();
        let bounded = read_strm_first_line(&huge).unwrap();
        assert_eq!(bounded.len(), MAX_STRM_PREVIEW_BYTES as usize);
        assert!(bounded.bytes().all(|b| b == b'a'));

        // Multi-byte UTF-8 sequence split at the 4 KiB boundary still returns a valid prefix
        let utf8_split = tmp.path().join("utf8_split.strm");
        let mut utf8_payload = "x".repeat(MAX_STRM_PREVIEW_BYTES as usize - 1);
        utf8_payload.push_str("电影测试");
        std::fs::write(&utf8_split, &utf8_payload).unwrap();
        let split_res = read_strm_first_line(&utf8_split).unwrap();
        assert_eq!(split_res.len(), MAX_STRM_PREVIEW_BYTES as usize - 1);

        let invalid_utf8 = tmp.path().join("binary.strm");
        std::fs::write(&invalid_utf8, [0xff, 0xfe, 0x00, 0x01]).unwrap();
        assert_eq!(read_strm_first_line(&invalid_utf8), None);
    }

    #[test]
    fn test_list_and_search_exclude_nested_data_dir_and_bad_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let allowed_root = tmp.path().join("allowed");
        let nested_data_dir = allowed_root.join("data_internal");
        let outside_dir = tmp.path().join("outside");
        let z_dir = allowed_root.join("ZDir");
        let a_dir = allowed_root.join("aDir");
        std::fs::create_dir_all(&nested_data_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::create_dir_all(&z_dir).unwrap();
        std::fs::create_dir_all(&a_dir).unwrap();

        let alpha_file = allowed_root.join("alpha.mkv");
        let beta_file = allowed_root.join("Beta.mkv");
        let clip_strm = allowed_root.join("clip.strm");
        let nested_db_file = nested_data_dir.join("secret_db.txt");
        let outside_secret = outside_dir.join("outside_secret.mkv");

        std::fs::write(&alpha_file, "video-a").unwrap();
        std::fs::write(&beta_file, "video-b").unwrap();
        std::fs::write(&clip_strm, "https://example.com/clip.mkv\nextra\n").unwrap();
        std::fs::write(&nested_db_file, "internal-db").unwrap();
        std::fs::write(&outside_secret, "top-secret").unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            symlink(&alpha_file, allowed_root.join("good_link.mkv")).unwrap();
            symlink(&outside_secret, allowed_root.join("escape_link.mkv")).unwrap();
            symlink(
                outside_dir.join("nonexistent.mkv"),
                allowed_root.join("dangling_link.mkv"),
            )
            .unwrap();
            symlink(&nested_db_file, allowed_root.join("data_link.txt")).unwrap();
        }

        let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
        let allowed_roots = vec![canon_allowed.clone()];

        let no_cancel = AtomicBool::new(false);
        let list_resp = list_local_directory_blocking(
            Some(&nested_data_dir),
            &allowed_root.to_string_lossy(),
            allowed_roots.clone(),
            &no_cancel,
        )
        .unwrap();

        let names: Vec<&str> = list_resp.entries.iter().map(|e| e.name.as_str()).collect();
        assert!(!names.contains(&"data_internal"));
        assert!(!names.contains(&"escape_link.mkv"));
        assert!(!names.contains(&"dangling_link.mkv"));
        assert!(!names.contains(&"data_link.txt"));

        // Directories sorted case-insensitively before files
        assert_eq!(&names[..2], &["aDir", "ZDir"]);
        assert!(names.contains(&"alpha.mkv"));
        assert!(names.contains(&"Beta.mkv"));
        assert!(names.contains(&"clip.strm"));
        #[cfg(unix)]
        assert!(names.contains(&"good_link.mkv"));

        let strm_entry = list_resp
            .entries
            .iter()
            .find(|e| e.name == "clip.strm")
            .unwrap();
        assert_eq!(
            strm_entry.strm_target.as_deref(),
            Some("https://example.com/clip.mkv")
        );

        // Search must prune nested data_dir and exclude escaping/dangling/data symlinks
        let secret_search = search_local_files_blocking(
            Some(&nested_data_dir),
            &allowed_root.to_string_lossy(),
            "secret".to_string(),
            "all",
            50,
            allowed_roots.clone(),
            &no_cancel,
        )
        .unwrap();
        assert!(secret_search.entries.is_empty());

        let data_search = search_local_files_blocking(
            Some(&nested_data_dir),
            &allowed_root.to_string_lossy(),
            "data".to_string(),
            "all",
            50,
            allowed_roots.clone(),
            &no_cancel,
        )
        .unwrap();
        assert!(data_search.entries.is_empty());

        #[cfg(unix)]
        {
            let link_search = search_local_files_blocking(
                Some(&nested_data_dir),
                &allowed_root.to_string_lossy(),
                "link".to_string(),
                "all",
                50,
                allowed_roots.clone(),
                &no_cancel,
            )
            .unwrap();
            let link_names: Vec<&str> = link_search
                .entries
                .iter()
                .map(|e| e.name.as_str())
                .collect();
            assert_eq!(link_names, vec!["good_link.mkv"]);
        }

        // Kind filter runs before returning results
        let video_search = search_local_files_blocking(
            Some(&nested_data_dir),
            &allowed_root.to_string_lossy(),
            "alpha".to_string(),
            "video",
            50,
            allowed_roots.clone(),
            &no_cancel,
        )
        .unwrap();
        assert_eq!(video_search.entries.len(), 1);
        assert_eq!(video_search.entries[0].name, "alpha.mkv");

        let dir_search = search_local_files_blocking(
            Some(&nested_data_dir),
            &allowed_root.to_string_lossy(),
            "alpha".to_string(),
            "dir",
            50,
            allowed_roots.clone(),
            &no_cancel,
        )
        .unwrap();
        assert!(dir_search.entries.is_empty());

        let cancelled = AtomicBool::new(true);
        let cancel_err = search_local_files_blocking(
            Some(&nested_data_dir),
            &allowed_root.to_string_lossy(),
            "alpha".to_string(),
            "all",
            50,
            allowed_roots,
            &cancelled,
        )
        .unwrap_err();
        assert!(
            super::super::super::blocking::is_blocking_fs_timeout_error(&cancel_err.to_string()),
            "expected timeout cancellation error, got: {}",
            cancel_err
        );
    }

    #[test]
    fn test_list_local_directory_blocking_aborts_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        let allowed_root = tmp.path().join("media");
        std::fs::create_dir_all(&allowed_root).unwrap();
        std::fs::write(allowed_root.join("alpha.mkv"), b"video").unwrap();

        let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
        let cancelled = AtomicBool::new(true);
        let err = list_local_directory_blocking(
            None,
            &allowed_root.to_string_lossy(),
            vec![canon_allowed],
            &cancelled,
        )
        .unwrap_err();
        assert!(
            super::super::super::blocking::is_blocking_fs_timeout_error(&err.to_string()),
            "expected timeout cancellation error, got: {}",
            err
        );
    }
}
