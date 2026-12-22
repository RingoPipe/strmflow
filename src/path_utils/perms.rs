#[cfg(not(unix))]
use super::windows_io::to_windows_io_path;
#[cfg(unix)]
use std::ffi::OsString;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

/// Copies inherited Unix permission bits and non-root ownership from `parent` onto a freshly
/// created directory `dir` (best-effort; non-fatal on non-root or FUSE/SMB/FAT filesystems).
///
/// The resulting mode unions `dir`'s current mode (reflecting process `umask`) with `parent`'s
/// mode so explicit `UMASK` settings and permissive media parents (e.g. `0777`, `0775`, `2775`)
/// compose cleanly without weakening private directories.
#[cfg(unix)]
pub fn sync_dir_perms_from_parent(dir: &Path, parent: &Path) {
    use std::os::unix::fs::{lchown, MetadataExt, PermissionsExt};

    let Ok(parent_meta) = std::fs::metadata(parent) else {
        return;
    };
    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else {
        return;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return;
    }

    let parent_uid = parent_meta.uid();
    let parent_gid = parent_meta.gid();
    if (parent_uid != 0 || parent_gid != 0)
        && (dir_meta.uid() != parent_uid || dir_meta.gid() != parent_gid)
    {
        let _ = lchown(dir, Some(parent_uid), Some(parent_gid));
    }

    let created_mode = dir_meta.mode() & 0o2777;
    let inherited_mode = parent_meta.mode() & 0o2777;
    let target_mode = created_mode | inherited_mode | 0o0700;
    if target_mode != (dir_meta.mode() & 0o7777) || (inherited_mode & 0o2000) != 0 {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(target_mode));
    }
}

#[cfg(not(unix))]
pub fn sync_dir_perms_from_parent(_dir: &Path, _parent: &Path) {}

/// Aligns an already-open freshly created file handle's Unix permissions and non-root ownership
/// with `parent` before atomic rename into place (fd-based, immune to symlink races).
#[cfg(unix)]
pub fn sync_file_perms_from_parent(file: &std::fs::File, parent: &Path) {
    use std::os::unix::fs::{fchown, MetadataExt, PermissionsExt};

    let Ok(parent_meta) = std::fs::metadata(parent) else {
        return;
    };
    let Ok(file_meta) = file.metadata() else {
        return;
    };

    let parent_uid = parent_meta.uid();
    let parent_gid = parent_meta.gid();
    if (parent_uid != 0 || parent_gid != 0)
        && (file_meta.uid() != parent_uid || file_meta.gid() != parent_gid)
    {
        let _ = fchown(file, Some(parent_uid), Some(parent_gid));
    }

    let created_mode = file_meta.mode() & 0o0666;
    let inherited_mode = parent_meta.mode() & 0o0666;
    let target_mode = created_mode | inherited_mode | 0o0600;
    if target_mode != (file_meta.mode() & 0o7777) {
        let _ = file.set_permissions(std::fs::Permissions::from_mode(target_mode));
    }
}

#[cfg(not(unix))]
pub fn sync_file_perms_from_parent(_file: &std::fs::File, _parent: &Path) {}

/// Best-effort alignment of a private staged regular file's Unix permissions and non-root
/// ownership with `dst_parent` before renaming it into `dst_parent`.
#[cfg(unix)]
pub fn sync_file_path_perms_from_parent(file_path: &Path, dst_parent: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(file_path) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return;
    }
    if let Ok(file) = std::fs::File::open(file_path) {
        sync_file_perms_from_parent(&file, dst_parent);
    }
}

#[cfg(not(unix))]
pub fn sync_file_path_perms_from_parent(_file_path: &Path, _dst_parent: &Path) {}

/// Creates `path` and any missing parent directories, inheriting the nearest existing ancestor
/// directory's Unix permission bits (unioned with the process `umask`) and non-root `uid:gid`
/// onto every newly created directory.
pub fn create_dir_all_inheriting_perms(path: &Path) -> std::io::Result<()> {
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(to_windows_io_path(path))
    }
    #[cfg(unix)]
    {
        if path.as_os_str().is_empty() {
            return Ok(());
        }
        if let Ok(meta) = std::fs::metadata(path) {
            if meta.is_dir() {
                return Ok(());
            }
            return std::fs::create_dir_all(path);
        }

        let mut missing: Vec<OsString> = Vec::new();
        let mut cur = path;
        let anchor: PathBuf = loop {
            if cur.as_os_str().is_empty() {
                break PathBuf::from(".");
            }
            if let Ok(meta) = std::fs::metadata(cur) {
                if meta.is_dir() {
                    break cur.to_path_buf();
                }
                return std::fs::create_dir_all(path);
            }
            match (cur.file_name(), cur.parent()) {
                (Some(name), Some(parent)) => {
                    missing.push(name.to_os_string());
                    cur = parent;
                }
                _ => return std::fs::create_dir_all(path),
            }
        };

        let mut built = anchor.clone();
        for seg in missing.into_iter().rev() {
            built.push(&seg);
            match std::fs::create_dir(&built) {
                Ok(()) => {
                    sync_dir_perms_from_parent(&built, &anchor);
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !std::fs::metadata(&built).is_ok_and(|m| m.is_dir()) {
                        return Err(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

/// Async wrapper around [`create_dir_all_inheriting_perms`] that avoids blocking Tokio workers.
pub async fn create_dir_all_inheriting_perms_async(path: &Path) -> std::io::Result<()> {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || create_dir_all_inheriting_perms(&owned))
        .await
        .map_err(std::io::Error::other)?
}
