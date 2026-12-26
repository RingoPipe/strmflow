use super::staging::{backup_path_for, copy_and_sync_file};
use anyhow::{anyhow, bail, Context, Result};
use std::io;
use std::path::Path;
#[cfg(any(windows, test))]
use std::time::Duration;

#[cfg(windows)]
const WINDOWS_ROLLBACK_MAX_ATTEMPTS: usize = 5;
#[cfg(windows)]
const WINDOWS_ROLLBACK_RETRY_DELAY: Duration = Duration::from_millis(100);

pub(in crate::updater::binary) fn is_transient_rename_lock_error(err: &io::Error) -> bool {
    if matches!(
        err.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock
    ) {
        return true;
    }
    // Windows ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
    #[cfg(any(windows, test))]
    if matches!(err.raw_os_error(), Some(5 | 32 | 33)) {
        return true;
    }
    false
}

#[cfg(any(windows, test))]
pub(crate) fn rollback_rename_with_retry<F>(
    backup: &Path,
    target_exe: &Path,
    max_attempts: usize,
    retry_delay: Duration,
    mut rename_fn: F,
) -> Result<()>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let attempts = max_attempts.max(1);
    let mut last_err = None;
    for attempt in 0..attempts {
        match rename_fn(backup, target_exe) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let retryable = is_transient_rename_lock_error(&err);
                last_err = Some(err);
                if !retryable || attempt + 1 >= attempts {
                    break;
                }
                if !retry_delay.is_zero() {
                    std::thread::sleep(retry_delay);
                }
            }
        }
    }
    let err = last_err.unwrap_or_else(|| io::Error::other("unknown rollback rename error"));
    bail!(
        "无法将备份文件 {} 恢复为 {} ({})；请手动重命名该 .bak 文件以恢复可执行程序",
        backup.display(),
        target_exe.display(),
        err
    )
}

/// Restores `<target_exe>.bak` back onto `target_exe` after a failed swap or restart.
pub fn restore_backup_executable(target_exe: &Path) -> Result<()> {
    let backup = backup_path_for(target_exe)?;
    let meta = std::fs::symlink_metadata(&backup)
        .map_err(|_| anyhow!("未找到可回滚的备份文件: {}", backup.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!("拒绝回滚非常规备份文件或符号链接: {}", backup.display());
    }
    #[cfg(unix)]
    {
        std::fs::rename(&backup, target_exe).with_context(|| {
            format!(
                "无法将备份文件 {} 恢复为 {}",
                backup.display(),
                target_exe.display()
            )
        })?;
        Ok(())
    }
    #[cfg(windows)]
    {
        rollback_rename_with_retry(
            &backup,
            target_exe,
            WINDOWS_ROLLBACK_MAX_ATTEMPTS,
            WINDOWS_ROLLBACK_RETRY_DELAY,
            |from, to| std::fs::rename(from, to),
        )
    }
}

/// Atomically replaces `target_exe` with `new_binary`, keeping a `.bak` rollback copy
/// until replacement succeeds.
pub fn replace_executable_atomically(target_exe: &Path, new_binary: &Path) -> Result<()> {
    let parent = target_exe
        .parent()
        .ok_or_else(|| anyhow!("无法定位当前可执行文件所在目录"))?;
    let file_name = target_exe
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow!("无效的当前可执行文件名"))?;

    let staged = parent.join(format!(".{}.update.tmp", file_name));
    let backup = backup_path_for(target_exe)?;

    copy_and_sync_file(new_binary, &staged)
        .with_context(|| format!("复制并同步新二进制到暂存路径失败: {}", staged.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(target_exe).map_or(0o755, |m| m.permissions().mode());
        if let Err(err) =
            std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(mode | 0o111))
        {
            let _ = std::fs::remove_file(&staged);
            return Err(err).context("设置暂存二进制可执行权限失败");
        }
        if let Err(err) = copy_and_sync_file(target_exe, &backup) {
            let _ = std::fs::remove_file(&staged);
            return Err(err)
                .with_context(|| format!("备份当前可执行文件失败: {}", backup.display()));
        }
        if let Err(err) = std::fs::rename(&staged, target_exe) {
            let _ = std::fs::remove_file(&staged);
            return Err(err).context("原子替换可执行文件失败");
        }
    }

    #[cfg(windows)]
    {
        if let Err(err) = std::fs::remove_file(&backup) {
            if err.kind() != io::ErrorKind::NotFound {
                let _ = std::fs::remove_file(&staged);
                return Err(err)
                    .with_context(|| format!("清理旧备份文件失败: {}", backup.display()));
            }
        }
        if let Err(err) = std::fs::rename(target_exe, &backup) {
            let _ = std::fs::remove_file(&staged);
            return Err(err)
                .with_context(|| format!("备份当前运行中可执行文件失败: {}", backup.display()));
        }
        if let Err(swap_err) = std::fs::rename(&staged, target_exe) {
            let _ = std::fs::remove_file(&staged);
            match rollback_rename_with_retry(
                &backup,
                target_exe,
                WINDOWS_ROLLBACK_MAX_ATTEMPTS,
                WINDOWS_ROLLBACK_RETRY_DELAY,
                |from, to| std::fs::rename(from, to),
            ) {
                Ok(()) => return Err(swap_err).context("替换新可执行文件失败，已回滚旧版本"),
                Err(rb_err) => {
                    bail!(
                        "替换新可执行文件失败 ({})，且自动回滚失败: {}",
                        swap_err,
                        rb_err
                    );
                }
            }
        }
    }

    Ok(())
}
