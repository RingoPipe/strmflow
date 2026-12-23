use crate::path_utils::windows_io::to_windows_io_path;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const ATOMIC_TMP_FILE_PREFIX: &str = ".sfm_";
pub const LEGACY_ATOMIC_TMP_FILE_PREFIX: &str = ".strmflow_meta_";
pub const ATOMIC_TMP_FILE_SUFFIX: &str = ".tmp";

/// Generates a compact 10-hex-character lowercase token from a fresh v4 UUID
/// to keep temporary and staging filenames short on Windows MAX_PATH / NTFS.
pub fn compact_temp_token() -> String {
    let bytes = Uuid::new_v4().into_bytes();
    format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4]
    )
}

pub(in crate::path_utils) fn non_empty_parent(path: &Path) -> Option<&Path> {
    path.parent().filter(|p| !p.as_os_str().is_empty())
}

#[cfg(unix)]
pub(super) fn sync_parent_dir(dst: &Path) {
    let parent = non_empty_parent(dst).unwrap_or_else(|| Path::new("."));
    if let Ok(dir) = std::fs::File::open(parent) {
        let _ = dir.sync_all();
    }
}

#[cfg(not(unix))]
pub(super) fn sync_parent_dir(_dst: &Path) {}

#[cfg(windows)]
fn is_windows_retryable_rename_err(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

pub fn unique_sibling_tmp_path(dst: &Path) -> PathBuf {
    let parent = non_empty_parent(dst).unwrap_or_else(|| Path::new("."));
    parent.join(format!(
        "{}{}{}",
        ATOMIC_TMP_FILE_PREFIX,
        compact_temp_token(),
        ATOMIC_TMP_FILE_SUFFIX
    ))
}

pub fn replace_file_atomically(tmp_path: &Path, dst: &Path) -> std::io::Result<()> {
    let io_tmp = to_windows_io_path(tmp_path);
    let io_dst = to_windows_io_path(dst);
    match std::fs::rename(io_tmp.as_ref(), io_dst.as_ref()) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            #[cfg(windows)]
            {
                if std::fs::symlink_metadata(io_dst.as_ref()).is_ok_and(|m| m.is_dir()) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::IsADirectory,
                        "destination path is a directory",
                    ));
                }
                let mut last_err = first_err;
                let retryable = is_windows_retryable_rename_err(&last_err)
                    || std::fs::symlink_metadata(io_dst.as_ref()).is_ok();
                if retryable {
                    for delay_ms in [10u64, 20, 40, 80, 100] {
                        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                        match std::fs::rename(io_tmp.as_ref(), io_dst.as_ref()) {
                            Ok(()) => return Ok(()),
                            Err(err) => {
                                last_err = err;
                                if !is_windows_retryable_rename_err(&last_err)
                                    && std::fs::symlink_metadata(io_dst.as_ref()).is_err()
                                {
                                    break;
                                }
                            }
                        }
                    }
                }
                Err(last_err)
            }
            #[cfg(not(windows))]
            {
                Err(first_err)
            }
        }
    }
}
