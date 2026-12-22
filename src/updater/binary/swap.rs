use super::cleanup::TempFileGuard;
use anyhow::{anyhow, bail, Context, Result};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SMOKE_TEST_TIMEOUT: Duration = Duration::from_secs(10);
const SMOKE_TEST_POLL_INTERVAL: Duration = Duration::from_millis(25);
#[cfg(windows)]
const WINDOWS_ROLLBACK_MAX_ATTEMPTS: usize = 5;
#[cfg(windows)]
const WINDOWS_ROLLBACK_RETRY_DELAY: Duration = Duration::from_millis(100);

pub(super) fn copy_reader_to_synced_file<R: Read>(reader: &mut R, dest: &Path) -> io::Result<()> {
    // Declare guard before writer so the file handle closes before unlink on Windows.
    let mut guard = TempFileGuard::new(dest.to_path_buf());
    let mut writer = std::fs::File::create(dest)?;
    io::copy(reader, &mut writer)?;
    writer.flush()?;
    writer.sync_all()?;
    guard.disarm();
    Ok(())
}

fn copy_and_sync_file(src: &Path, dest: &Path) -> io::Result<()> {
    let mut reader = std::fs::File::open(src)?;
    copy_reader_to_synced_file(&mut reader, dest)
}

pub(super) fn is_transient_rename_lock_error(err: &io::Error) -> bool {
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

/// Restores `<target_exe>.bak` back onto `target_exe` after a failed swap or restart.
pub fn restore_backup_executable(target_exe: &Path) -> Result<()> {
    let backup = backup_path_for(target_exe)?;
    if !backup.exists() {
        bail!("未找到可回滚的备份文件: {}", backup.display());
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

/// Executes `<binary_path> --version` with a bounded timeout to verify the extracted binary is
/// runnable and matches StrmFlow before replacing the installed executable.
pub(crate) fn smoke_test_binary_with_timeout(
    binary_path: &Path,
    timeout: Duration,
) -> Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(binary_path)
            .map(|m| m.permissions().mode())
            .unwrap_or(0o755);
        std::fs::set_permissions(binary_path, std::fs::Permissions::from_mode(mode | 0o111))
            .with_context(|| {
                format!("设置待验证二进制可执行权限失败: {}", binary_path.display())
            })?;
    }

    let mut child = Command::new(binary_path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| {
            format!(
                "启动待验证二进制自检 (--version) 失败: {}",
                binary_path.display()
            )
        })?;

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    bail!(
                        "新版本二进制自检 (--version) 超时 ({:?})，已中止替换",
                        timeout
                    );
                }
                std::thread::sleep(SMOKE_TEST_POLL_INTERVAL);
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err).context("等待新版本二进制自检 (--version) 退出失败");
            }
        }
    };

    let mut stdout_buf = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_end(&mut stdout_buf);
    }
    let mut stderr_buf = Vec::new();
    if let Some(mut err_out) = child.stderr.take() {
        let _ = err_out.read_to_end(&mut stderr_buf);
    }

    let stdout_text = String::from_utf8_lossy(&stdout_buf).trim().to_string();
    let stderr_text = String::from_utf8_lossy(&stderr_buf).trim().to_string();

    if !status.success() {
        let detail = if !stderr_text.is_empty() {
            stderr_text
        } else if !stdout_text.is_empty() {
            stdout_text
        } else {
            "无输出".to_string()
        };
        bail!(
            "新版本二进制自检 (--version) 失败 (exit {:?}): {}",
            status.code(),
            detail
        );
    }

    if stdout_text.is_empty() || !stdout_text.to_ascii_lowercase().contains("strmflow") {
        bail!("新版本二进制自检 (--version) 输出异常: {:?}", stdout_text);
    }

    Ok(stdout_text)
}

pub fn smoke_test_binary(binary_path: &Path) -> Result<String> {
    smoke_test_binary_with_timeout(binary_path, SMOKE_TEST_TIMEOUT)
}

/// Restarts the process into the updated binary after HTTP drain, SQLite WAL close, and Tokio
/// runtime teardown have completed.
///
/// On Unix, replaces the process in-place via `exec()` and falls back to restoring and re-execing
/// `.bak` on failure. On Windows, spawns a detached replacement process and falls back to
/// restoring and respawning `.bak` if spawning fails.
pub fn perform_self_restart(canonical_exe: &Path, args: &[OsString]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = Command::new(canonical_exe).args(args).exec();
        tracing::error!(
            exe = %canonical_exe.display(),
            error = %err,
            "Failed to exec updated binary; attempting rollback to .bak"
        );
        restore_backup_executable(canonical_exe)
            .with_context(|| format!("执行新版本二进制失败 ({})，且回滚 .bak 备份失败", err))?;
        let fallback_err = Command::new(canonical_exe).args(args).exec();
        bail!(
            "执行新版本二进制失败 ({})，回滚 .bak 后重新启动旧版本也失败: {}",
            err,
            fallback_err
        )
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

        let spawn_detached = |exe: &Path| {
            Command::new(exe)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
                .spawn()
        };

        match spawn_detached(canonical_exe) {
            Ok(_) => Ok(()),
            Err(err) => {
                tracing::error!(
                    exe = %canonical_exe.display(),
                    error = %err,
                    "Failed to spawn updated binary on Windows; attempting rollback to .bak"
                );
                if let Err(rb_err) = restore_backup_executable(canonical_exe) {
                    bail!(
                        "启动新版本二进制失败 ({})，且回滚 .bak 备份失败: {}",
                        err,
                        rb_err
                    );
                }
                match spawn_detached(canonical_exe) {
                    Ok(_) => {
                        tracing::warn!(
                            exe = %canonical_exe.display(),
                            error = %err,
                            "Rolled back to .bak and respawned previous binary on Windows"
                        );
                        Ok(())
                    }
                    Err(fallback_err) => {
                        bail!(
                            "启动新版本二进制失败 ({})，回滚 .bak 后重新启动旧版本也失败: {}",
                            err,
                            fallback_err
                        )
                    }
                }
            }
        }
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
        let mode = std::fs::metadata(target_exe)
            .map(|m| m.permissions().mode())
            .unwrap_or(0o755);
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
