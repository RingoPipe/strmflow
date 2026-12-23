use super::replace::restore_backup_executable;
#[cfg(unix)]
use anyhow::Context;
use anyhow::{bail, Result};
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
#[cfg(windows)]
use std::process::Stdio;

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
