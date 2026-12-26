use anyhow::{bail, Context, Result};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SMOKE_TEST_TIMEOUT: Duration = Duration::from_secs(10);
const SMOKE_TEST_POLL_INTERVAL: Duration = Duration::from_millis(25);
const MAX_SMOKE_TEST_OUTPUT_BYTES: u64 = 16 * 1024;

/// Executes `<binary_path> --version` with a bounded timeout to verify the extracted binary is
/// runnable and matches StrmFlow before replacing the installed executable.
pub(crate) fn smoke_test_binary_with_timeout(
    binary_path: &Path,
    timeout: Duration,
) -> Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(binary_path).map_or(0o755, |m| m.permissions().mode());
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

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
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
    if let Some(out) = child.stdout.take() {
        let _ = out
            .take(MAX_SMOKE_TEST_OUTPUT_BYTES)
            .read_to_end(&mut stdout_buf);
    }
    let mut stderr_buf = Vec::new();
    if let Some(err_out) = child.stderr.take() {
        let _ = err_out
            .take(MAX_SMOKE_TEST_OUTPUT_BYTES)
            .read_to_end(&mut stderr_buf);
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
