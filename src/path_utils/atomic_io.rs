use super::perms::{create_dir_all_inheriting_perms, sync_file_perms_from_parent};
use super::windows_io::to_windows_io_path;
use crate::job_control::JobControl;
use anyhow::Result;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const ATOMIC_TMP_FILE_PREFIX: &str = ".sfm_";
pub const LEGACY_ATOMIC_TMP_FILE_PREFIX: &str = ".strmflow_meta_";
pub const ATOMIC_TMP_FILE_SUFFIX: &str = ".tmp";
pub(crate) const ATOMIC_COPY_CHUNK_BYTES: usize = 256 * 1024;

/// Generates a compact 10-hex-character lowercase token from a fresh v4 UUID
/// to keep temporary and staging filenames short on Windows MAX_PATH / NTFS.
pub fn compact_temp_token() -> String {
    let bytes = Uuid::new_v4().into_bytes();
    format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4]
    )
}

pub(super) fn non_empty_parent(path: &Path) -> Option<&Path> {
    path.parent().filter(|p| !p.as_os_str().is_empty())
}

#[cfg(unix)]
fn sync_parent_dir(dst: &Path) {
    let parent = non_empty_parent(dst).unwrap_or_else(|| Path::new("."));
    if let Ok(dir) = std::fs::File::open(parent) {
        let _ = dir.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent_dir(_dst: &Path) {}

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

fn atomic_write_file_inner(dst: &Path, bytes: &[u8], sync: bool) -> Result<()> {
    let parent_dir = non_empty_parent(dst);
    if let Some(p) = parent_dir {
        create_dir_all_inheriting_perms(p)?;
    }
    let tmp_path = unique_sibling_tmp_path(dst);
    let io_tmp = to_windows_io_path(&tmp_path);
    let res = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(io_tmp.as_ref())?;
        file.write_all(bytes)?;
        file.flush()?;
        if sync {
            file.sync_all()?;
        }
        if let Some(p) = parent_dir {
            sync_file_perms_from_parent(&file, p);
        }
        drop(file);
        replace_file_atomically(&tmp_path, dst)?;
        if sync {
            sync_parent_dir(dst);
        }
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(io_tmp.as_ref());
    }
    res?;
    Ok(())
}

pub fn atomic_write_file(dst: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_file_inner(dst, bytes, false)
}

/// Atomically writes `bytes` to `dst` via a freshly created sibling temp file, fsyncing the
/// file (and parent directory on Unix) before/after rename for crash-recovery durability.
pub fn atomic_write_file_synced(dst: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_file_inner(dst, bytes, true)
}

pub fn atomic_copy_file(src: &Path, dst: &Path, ctrl: Option<&JobControl>) -> Result<()> {
    if ctrl.is_some_and(JobControl::is_cancelled) {
        anyhow::bail!("任务已取消");
    }
    let parent_dir = non_empty_parent(dst);
    if let Some(p) = parent_dir {
        create_dir_all_inheriting_perms(p)?;
    }
    let tmp_path = unique_sibling_tmp_path(dst);
    let io_src = to_windows_io_path(src);
    let io_tmp = to_windows_io_path(&tmp_path);
    let res = (|| -> std::io::Result<()> {
        let mut reader = std::fs::File::open(io_src.as_ref())?;
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(io_tmp.as_ref())?;
        let mut buf = vec![0u8; ATOMIC_COPY_CHUNK_BYTES];
        loop {
            if ctrl.is_some_and(JobControl::is_cancelled) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "任务已取消",
                ));
            }
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
        }
        writer.flush()?;
        if let Some(p) = parent_dir {
            sync_file_perms_from_parent(&writer, p);
        }
        drop(writer);
        if ctrl.is_some_and(JobControl::is_cancelled) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "任务已取消",
            ));
        }
        replace_file_atomically(&tmp_path, dst)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(io_tmp.as_ref());
    }
    res?;
    Ok(())
}

/// Copies `src` to `dst` via a sibling temporary file without ever overwriting an existing `dst`.
pub fn atomic_copy_file_no_clobber(src: &Path, dst: &Path) -> std::io::Result<()> {
    atomic_copy_file_no_clobber_cancellable(src, dst, || false)
}

/// Copies `src` to `dst` in `ATOMIC_COPY_CHUNK_BYTES` chunks via a sibling temporary file
/// without ever overwriting an existing `dst`, checking `is_cancelled` before each chunk
/// and cleaning up the temporary file on cancellation or error.
pub fn atomic_copy_file_no_clobber_cancellable<F>(
    src: &Path,
    dst: &Path,
    mut is_cancelled: F,
) -> std::io::Result<()>
where
    F: FnMut() -> bool,
{
    if is_cancelled() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "operation cancelled",
        ));
    }
    if std::fs::symlink_metadata(to_windows_io_path(dst)).is_ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "destination already exists",
        ));
    }
    let parent_dir = non_empty_parent(dst);
    if let Some(p) = parent_dir {
        create_dir_all_inheriting_perms(p)?;
    }
    let tmp_path = unique_sibling_tmp_path(dst);
    let io_src = to_windows_io_path(src);
    let io_tmp = to_windows_io_path(&tmp_path);
    let res = (|| -> std::io::Result<()> {
        let mut reader = std::fs::File::open(io_src.as_ref())?;
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(io_tmp.as_ref())?;
        let mut buf = vec![0u8; ATOMIC_COPY_CHUNK_BYTES];
        loop {
            if is_cancelled() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "operation cancelled",
                ));
            }
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            };
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
        }
        writer.flush()?;
        if let Some(p) = parent_dir {
            sync_file_perms_from_parent(&writer, p);
        }
        drop(writer);
        if is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "operation cancelled",
            ));
        }
        promote_temp_file_no_clobber(&tmp_path, dst)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(io_tmp.as_ref());
    }
    res
}

fn promote_temp_file_no_clobber(tmp_path: &Path, dst: &Path) -> std::io::Result<()> {
    let io_tmp = to_windows_io_path(tmp_path);
    let io_dst = to_windows_io_path(dst);
    #[cfg(unix)]
    {
        match std::fs::hard_link(io_tmp.as_ref(), io_dst.as_ref()) {
            Ok(()) => {
                let _ = std::fs::remove_file(io_tmp.as_ref());
                Ok(())
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(err),
            Err(_) => {
                if std::fs::symlink_metadata(io_dst.as_ref()).is_ok() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        "destination already exists",
                    ));
                }
                std::fs::rename(io_tmp.as_ref(), io_dst.as_ref())
            }
        }
    }
    #[cfg(not(unix))]
    {
        if std::fs::symlink_metadata(io_dst.as_ref()).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "destination already exists",
            ));
        }
        std::fs::rename(io_tmp.as_ref(), io_dst.as_ref())
    }
}
