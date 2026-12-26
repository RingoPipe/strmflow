use crate::engine::media_migrate::LocalMoveConflictPolicy;
use crate::path_utils::{atomic_copy_file, create_dir_all_inheriting_perms, to_windows_io_path};
use std::path::Path;

const SHOW_ROOT_META_FILES: &[&str] = &[
    "tvshow.nfo",
    "poster.jpg",
    "poster.jpeg",
    "poster.png",
    "poster.webp",
    "folder.jpg",
    "folder.png",
    "fanart.jpg",
    "fanart.jpeg",
    "fanart.png",
    "banner.jpg",
    "banner.png",
    "clearlogo.png",
    "clearart.png",
    "landscape.jpg",
    "thumb.jpg",
];

const SEASON_SHARED_META_FILES: &[&str] = &[
    "season.nfo",
    "poster.jpg",
    "poster.jpeg",
    "poster.png",
    "poster.webp",
    "folder.jpg",
    "folder.png",
    "fanart.jpg",
    "fanart.jpeg",
    "fanart.png",
    "banner.jpg",
    "banner.png",
    "landscape.jpg",
    "thumb.jpg",
];

fn should_copy_file_with_policy(
    src_file: &Path,
    dst_file: &Path,
    policy: LocalMoveConflictPolicy,
) -> bool {
    let dst_file_io = to_windows_io_path(dst_file);
    if !dst_file_io.exists() {
        return true;
    }
    match policy {
        LocalMoveConflictPolicy::SkipExisting => false,
        LocalMoveConflictPolicy::KeepNewer => {
            let src_file_io = to_windows_io_path(src_file);
            let src_m = std::fs::symlink_metadata(src_file_io.as_ref())
                .ok()
                .and_then(|m| m.modified().ok());
            let dst_m = std::fs::symlink_metadata(dst_file_io.as_ref())
                .ok()
                .and_then(|m| m.modified().ok());
            !matches!((src_m, dst_m), (Some(sm), Some(dm)) if sm <= dm)
        }
        LocalMoveConflictPolicy::Overwrite => true,
    }
}

fn is_season_artwork_at_show_root(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("season")
        && (lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".png")
            || lower.ends_with(".webp"))
}

fn copy_named_meta_files(
    src_dir: &Path,
    dst_dir: &Path,
    names: &[&str],
    policy: LocalMoveConflictPolicy,
) -> usize {
    let src_io = to_windows_io_path(src_dir);
    if !src_io.is_dir() {
        return 0;
    }
    let _ = create_dir_all_inheriting_perms(dst_dir);
    let mut copied = 0usize;
    for name in names {
        let src_file = src_dir.join(name);
        if !to_windows_io_path(&src_file).is_file() {
            continue;
        }
        let dst_file = dst_dir.join(name);
        if !should_copy_file_with_policy(&src_file, &dst_file, policy) {
            continue;
        }
        if atomic_copy_file(&src_file, &dst_file, None).is_ok() {
            copied += 1;
        }
    }
    copied
}

pub(in crate::media_catalog) fn copy_show_root_metadata_non_destructive(
    src_show_dir: &Path,
    dst_show_dir: &Path,
    policy: LocalMoveConflictPolicy,
) -> usize {
    let src_io = to_windows_io_path(src_show_dir);
    if !src_io.is_dir() {
        return 0;
    }
    let mut copied =
        copy_named_meta_files(src_show_dir, dst_show_dir, SHOW_ROOT_META_FILES, policy);

    if let Ok(rd) = std::fs::read_dir(src_io.as_ref()) {
        for ent in rd.flatten() {
            let fname = ent.file_name().to_string_lossy().to_string();
            let ft = match ent.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_file() && is_season_artwork_at_show_root(&fname) {
                let src_file = src_show_dir.join(&fname);
                let dst_file = dst_show_dir.join(&fname);
                if should_copy_file_with_policy(&src_file, &dst_file, policy)
                    && atomic_copy_file(&src_file, &dst_file, None).is_ok()
                {
                    copied += 1;
                }
            } else if ft.is_dir() && fname.eq_ignore_ascii_case(".actors") {
                let src_actors = src_show_dir.join(&fname);
                let dst_actors = dst_show_dir.join(&fname);
                let _ = create_dir_all_inheriting_perms(&dst_actors);
                if let Ok(ard) = std::fs::read_dir(to_windows_io_path(&src_actors).as_ref()) {
                    for aent in ard.flatten() {
                        if !aent.file_type().map(|t| t.is_file()).unwrap_or(false) {
                            continue;
                        }
                        let aname = aent.file_name().to_string_lossy().to_string();
                        let sf = src_actors.join(&aname);
                        let df = dst_actors.join(&aname);
                        if should_copy_file_with_policy(&sf, &df, policy)
                            && atomic_copy_file(&sf, &df, None).is_ok()
                        {
                            copied += 1;
                        }
                    }
                }
            }
        }
    }
    copied
}

pub(in crate::media_catalog) fn copy_season_shared_metadata_non_destructive(
    src_season_dir: &Path,
    dst_season_dir: &Path,
    policy: LocalMoveConflictPolicy,
) -> usize {
    copy_named_meta_files(
        src_season_dir,
        dst_season_dir,
        SEASON_SHARED_META_FILES,
        policy,
    )
}
