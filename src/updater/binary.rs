use crate::outbound::OutboundPolicy;
use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Returns the preferred (and legacy fallback) GitHub Release archive suffixes plus the
/// extracted binary filename for the current OS/architecture.
pub fn current_release_asset_spec() -> Option<(&'static [&'static str], &'static str)> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Some((
            &["-linux-amd64.tar.gz", "-x86_64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        ))
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        Some((
            &["-linux-arm64.tar.gz", "-aarch64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        ))
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some((
            &["-windows-amd64.zip", "-x86_64-pc-windows-msvc.zip"],
            "strmflow.exe",
        ))
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some((
            &["-macos-arm64.tar.gz", "-aarch64-apple-darwin.tar.gz"],
            "strmflow",
        ))
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Some((
            &["-macos-amd64.tar.gz", "-x86_64-apple-darwin.tar.gz"],
            "strmflow",
        ))
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64")
    )))]
    {
        None
    }
}

/// Verifies `actual_bytes` against the matching `filename` entry in `SHA256SUMS.txt`.
pub fn verify_sha256_sums(sums_text: &str, filename: &str, actual_bytes: &[u8]) -> Result<()> {
    let expected = sums_text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?.trim();
        let name = parts.next()?.trim().trim_start_matches('*');
        if name == filename && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            Some(hash.to_ascii_lowercase())
        } else {
            None
        }
    });

    let Some(expected_hex) = expected else {
        bail!("SHA256SUMS.txt 中未找到 {} 的校验记录", filename);
    };

    let mut hasher = Sha256::new();
    hasher.update(actual_bytes);
    let actual_hex = format!("{:x}", hasher.finalize());

    if actual_hex != expected_hex {
        bail!(
            "安装包 {} SHA-256 校验失败（期望 {}，实际 {}）",
            filename,
            expected_hex,
            actual_hex
        );
    }
    Ok(())
}

fn extract_binary_from_archive(
    archive_path: &Path,
    extract_dir: &Path,
    binary_name: &str,
) -> Result<PathBuf> {
    std::fs::create_dir_all(extract_dir)?;
    let archive_name = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let status = if archive_name.ends_with(".tar.gz") {
        std::process::Command::new("tar")
            .arg("-xzf")
            .arg(archive_path)
            .arg("-C")
            .arg(extract_dir)
            .status()
            .context("执行 tar 解压更新包失败")?
    } else if archive_name.ends_with(".zip") {
        #[cfg(windows)]
        {
            std::process::Command::new("tar")
                .arg("-xf")
                .arg(archive_path)
                .arg("-C")
                .arg(extract_dir)
                .status()
                .context("执行 tar 解压 ZIP 更新包失败")?
        }
        #[cfg(not(windows))]
        {
            std::process::Command::new("unzip")
                .arg("-o")
                .arg(archive_path)
                .arg("-d")
                .arg(extract_dir)
                .status()
                .context("执行 unzip 解压更新包失败")?
        }
    } else {
        bail!("不支持的更新包格式: {}", archive_name);
    };

    if !status.success() {
        bail!("解压更新包失败，退出码 {:?}", status.code());
    }

    let direct = extract_dir.join(binary_name);
    if direct.is_file() {
        return Ok(direct);
    }
    for entry in walkdir::WalkDir::new(extract_dir)
        .max_depth(3)
        .into_iter()
        .flatten()
    {
        if entry.file_type().is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(binary_name))
        {
            return Ok(entry.into_path());
        }
    }
    bail!("更新包中未找到可执行文件 {}", binary_name)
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
    let backup = parent.join(format!("{}.bak", file_name));

    std::fs::copy(new_binary, &staged)
        .with_context(|| format!("复制新二进制到暂存路径失败: {}", staged.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(target_exe)
            .map(|m| m.permissions().mode())
            .unwrap_or(0o755);
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(mode | 0o111))?;
        let _ = std::fs::copy(target_exe, &backup);
        if let Err(err) = std::fs::rename(&staged, target_exe) {
            let _ = std::fs::remove_file(&staged);
            return Err(err).context("原子替换可执行文件失败");
        }
    }

    #[cfg(windows)]
    {
        let _ = std::fs::remove_file(&backup);
        std::fs::rename(target_exe, &backup)
            .with_context(|| format!("备份当前运行中可执行文件失败: {}", backup.display()))?;
        if let Err(err) = std::fs::rename(&staged, target_exe) {
            let _ = std::fs::rename(&backup, target_exe);
            let _ = std::fs::remove_file(&staged);
            return Err(err).context("替换新可执行文件失败，已回滚旧版本");
        }
    }

    Ok(())
}

pub async fn apply_native_binary_update(
    client: &reqwest::Client,
    policy: &OutboundPolicy,
    asset_name: &str,
    asset_url: &str,
    checksums_url: &str,
    binary_name: &str,
) -> Result<String> {
    let validated_checksums_url = policy
        .validate_url(checksums_url)
        .map_err(|e| anyhow!("SHA256SUMS.txt 下载地址无效: {}", e))?;
    let validated_asset_url = policy
        .validate_url(asset_url)
        .map_err(|e| anyhow!("更新包 {} 下载地址无效: {}", asset_name, e))?;

    let current_exe = std::env::current_exe().context("无法获取当前可执行文件路径")?;

    let sums_resp = client
        .get(validated_checksums_url)
        .send()
        .await
        .map_err(|e| super::format_request_error("下载 SHA256SUMS.txt 失败", e))?;
    if !sums_resp.status().is_success() {
        bail!(
            "下载 SHA256SUMS.txt 失败 (HTTP {})",
            sums_resp.status().as_u16()
        );
    }
    let sums_text = sums_resp.text().await.context("读取 SHA256SUMS.txt 失败")?;

    let asset_resp =
        client.get(validated_asset_url).send().await.map_err(|e| {
            super::format_request_error(&format!("下载更新包 {} 失败", asset_name), e)
        })?;
    if !asset_resp.status().is_success() {
        bail!(
            "下载更新包 {} 失败 (HTTP {})",
            asset_name,
            asset_resp.status().as_u16()
        );
    }
    let archive_bytes = asset_resp
        .bytes()
        .await
        .with_context(|| format!("读取更新包 {} 数据失败", asset_name))?;

    verify_sha256_sums(&sums_text, asset_name, &archive_bytes)?;

    let asset_name_owned = asset_name.to_string();
    let binary_name_owned = binary_name.to_string();
    let exe_clone = current_exe.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let tmp_dir = std::env::temp_dir().join(format!(
            "strmflow-self-update-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir)?;
        let res = (|| {
            let archive_path = tmp_dir.join(&asset_name_owned);
            std::fs::write(&archive_path, &archive_bytes)?;
            let extract_dir = tmp_dir.join("extracted");
            let new_bin =
                extract_binary_from_archive(&archive_path, &extract_dir, &binary_name_owned)?;
            replace_executable_atomically(&exe_clone, &new_bin)?;
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        res
    })
    .await
    .map_err(|e| anyhow!("二进制替换任务异常中断: {}", e))??;

    Ok(format!(
        "已完成 SHA-256 校验并替换二进制文件（{}），服务即将优雅退出以便由进程守护自动拉起新版本",
        current_exe.display()
    ))
}
