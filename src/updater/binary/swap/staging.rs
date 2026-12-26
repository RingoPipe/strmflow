use super::super::cleanup::TempFileGuard;
use anyhow::{anyhow, Context, Result};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub(in crate::updater::binary) fn copy_reader_to_synced_file<R: Read>(
    reader: &mut R,
    dest: &Path,
) -> io::Result<()> {
    match std::fs::symlink_metadata(dest) {
        Ok(meta) => {
            if meta.file_type().is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::IsADirectory,
                    "staging destination is a directory",
                ));
            }
            std::fs::remove_file(dest)?;
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    // Declare guard before writer so the file handle closes before unlink on Windows.
    let mut guard = TempFileGuard::new(dest.to_path_buf());
    let mut writer = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)?;
    io::copy(reader, &mut writer)?;
    writer.flush()?;
    writer.sync_all()?;
    guard.disarm();
    Ok(())
}

pub(super) fn copy_and_sync_file(src: &Path, dest: &Path) -> io::Result<()> {
    let mut reader = std::fs::File::open(src)?;
    copy_reader_to_synced_file(&mut reader, dest)
}

/// Resolves `path` to its canonical target path so symlinked installations update the real binary.
pub fn resolve_canonical_exe(path: &Path) -> Result<PathBuf> {
    crate::path_utils::canonicalize_clean(path)
        .with_context(|| format!("解析可执行文件规范路径失败: {}", path.display()))
}

/// Resolves the current running executable to its canonical target path.
pub fn resolve_canonical_current_exe() -> Result<PathBuf> {
    let raw = std::env::current_exe().context("无法获取当前可执行文件路径")?;
    resolve_canonical_exe(&raw)
}

/// Computes the `.bak` rollback path alongside `target_exe`.
pub fn backup_path_for(target_exe: &Path) -> Result<PathBuf> {
    let parent = target_exe
        .parent()
        .ok_or_else(|| anyhow!("无法定位当前可执行文件所在目录"))?;
    let file_name = target_exe
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow!("无效的当前可执行文件名"))?;
    Ok(parent.join(format!("{}.bak", file_name)))
}

/// Removes a stale `<target_exe>.bak` file if present, returning `true` when deleted.
pub fn cleanup_stale_backup(target_exe: &Path) -> io::Result<bool> {
    let Ok(backup) = backup_path_for(target_exe) else {
        return Ok(false);
    };
    match std::fs::remove_file(&backup) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}
