use super::{non_empty_parent, replace_file_atomically, unique_sibling_tmp_path};
use crate::job_control::JobControl;
use crate::path_utils::perms::{create_dir_all_inheriting_perms, sync_file_perms_from_parent};
use crate::path_utils::windows_io::to_windows_io_path;
use anyhow::Result;
use std::io::{Read, Write};
use std::path::Path;

pub(crate) const ATOMIC_COPY_CHUNK_BYTES: usize = 256 * 1024;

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
