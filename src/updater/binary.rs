use crate::outbound::OutboundPolicy;
use anyhow::{anyhow, bail, Context, Result};
use futures::StreamExt;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
#[cfg(any(windows, test))]
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub(crate) const MAX_CHECKSUMS_BYTES: usize = 64 * 1024;
pub(crate) const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_EXTRACTED_BINARY_BYTES: u64 = 256 * 1024 * 1024;
pub const SELF_UPDATE_TEMP_DIR_PREFIX: &str = "strmflow-self-update-";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UpdaterCleanupReport {
    pub removed_files: usize,
    pub removed_dirs: usize,
}

/// Best-effort cleanup of stale updater artifacts beside `exe_path` (`<exe>.bak`,
/// `.<exe>.update.tmp`) and leftover `strmflow-self-update-*` folders inside `temp_dir`.
pub fn cleanup_stale_update_artifacts_in(
    exe_path: Option<&Path>,
    temp_dir: &Path,
) -> UpdaterCleanupReport {
    let mut report = UpdaterCleanupReport::default();

    if let Some(exe) = exe_path {
        if let (Some(parent), Some(file_name)) =
            (exe.parent(), exe.file_name().and_then(|s| s.to_str()))
        {
            let candidates = [
                parent.join(format!(".{}.update.tmp", file_name)),
                parent.join(format!("{}.bak", file_name)),
            ];
            for path in candidates {
                let is_file =
                    std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file());
                if !is_file {
                    continue;
                }
                match std::fs::remove_file(&path) {
                    Ok(()) => report.removed_files += 1,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => {
                        tracing::warn!(
                            path = %path.display(),
                            error = %err,
                            "Failed to remove stale updater artifact file on startup"
                        );
                    }
                }
            }
        }
    }

    match std::fs::read_dir(temp_dir) {
        Ok(rd) => {
            for entry in rd.flatten() {
                let name = entry.file_name();
                if !name
                    .to_string_lossy()
                    .starts_with(SELF_UPDATE_TEMP_DIR_PREFIX)
                {
                    continue;
                }
                let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir());
                if !is_dir {
                    continue;
                }
                let path = entry.path();
                match std::fs::remove_dir_all(&path) {
                    Ok(()) => report.removed_dirs += 1,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => {
                        tracing::warn!(
                            path = %path.display(),
                            error = %err,
                            "Failed to remove stale updater temp directory on startup"
                        );
                    }
                }
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => {
            tracing::warn!(
                path = %temp_dir.display(),
                error = %err,
                "Failed to scan temp directory for stale updater folders on startup"
            );
        }
    }

    report
}

/// Best-effort startup cleanup for stale native-binary self-update leftovers.
pub fn cleanup_stale_update_artifacts() -> UpdaterCleanupReport {
    let current_exe = std::env::current_exe().ok();
    let temp_dir = std::env::temp_dir();
    cleanup_stale_update_artifacts_in(current_exe.as_deref(), &temp_dir)
}

#[cfg(windows)]
const WINDOWS_ROLLBACK_MAX_ATTEMPTS: usize = 5;
#[cfg(windows)]
const WINDOWS_ROLLBACK_RETRY_DELAY: Duration = Duration::from_millis(100);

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

/// Verifies a precomputed lowercase SHA-256 hex digest against the matching `filename` entry
/// in `SHA256SUMS.txt`.
pub(crate) fn verify_sha256_hex(sums_text: &str, filename: &str, actual_hex: &str) -> Result<()> {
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

    let normalized_actual = actual_hex.trim().to_ascii_lowercase();
    if normalized_actual != expected_hex {
        bail!(
            "安装包 {} SHA-256 校验失败（期望 {}，实际 {}）",
            filename,
            expected_hex,
            normalized_actual
        );
    }
    Ok(())
}

/// Verifies `actual_bytes` against the matching `filename` entry in `SHA256SUMS.txt`.
pub fn verify_sha256_sums(sums_text: &str, filename: &str, actual_bytes: &[u8]) -> Result<()> {
    let mut hasher = Sha256::new();
    hasher.update(actual_bytes);
    let actual_hex = format!("{:x}", hasher.finalize());
    verify_sha256_hex(sums_text, filename, &actual_hex)
}

pub(crate) async fn download_text_with_limit(
    resp: reqwest::Response,
    max_bytes: usize,
    label: &str,
) -> Result<String> {
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes as u64 {
            bail!("{} 大小 {} 字节超过上限 {} 字节", label, cl, max_bytes);
        }
    }
    let mut buf = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk
            .map_err(|e| super::format_request_error(&format!("读取 {} 数据失败", label), e))?;
        let next_len = buf
            .len()
            .checked_add(chunk.len())
            .ok_or_else(|| anyhow!("{} 大小计算溢出", label))?;
        if next_len > max_bytes {
            bail!("{} 大小超过上限 {} 字节", label, max_bytes);
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf).with_context(|| format!("{} 不是有效的 UTF-8 文本", label))
}

pub(crate) async fn download_file_with_sha256(
    resp: reqwest::Response,
    dest_path: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<String> {
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes {
            bail!("{} 大小 {} 字节超过上限 {} 字节", label, cl, max_bytes);
        }
    }
    let mut file = tokio::fs::File::create(dest_path)
        .await
        .with_context(|| format!("创建临时下载文件失败: {}", dest_path.display()))?;
    let mut hasher = Sha256::new();
    let mut total_bytes = 0u64;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk
            .map_err(|e| super::format_request_error(&format!("读取 {} 数据失败", label), e))?;
        let next_total = total_bytes
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| anyhow!("{} 大小计算溢出", label))?;
        if next_total > max_bytes {
            bail!("{} 大小超过上限 {} 字节", label, max_bytes);
        }
        hasher.update(&chunk);
        file.write_all(&chunk)
            .await
            .with_context(|| format!("写入临时下载文件失败: {}", dest_path.display()))?;
        total_bytes = next_total;
    }
    file.flush()
        .await
        .with_context(|| format!("刷新临时下载文件失败: {}", dest_path.display()))?;
    file.sync_all()
        .await
        .with_context(|| format!("同步临时下载文件失败: {}", dest_path.display()))?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn validate_archive_entry_path(raw: &Path) -> Result<PathBuf> {
    let raw_str = raw
        .to_str()
        .ok_or_else(|| anyhow!("更新包包含无效的 UTF-8 文件路径"))?;
    if raw_str.is_empty() || raw_str.contains('\0') {
        bail!("更新包包含非法空路径或 NUL 字节");
    }
    if raw_str.starts_with('/') || raw_str.starts_with('\\') {
        bail!("更新包包含非法绝对路径: {}", raw_str);
    }
    if raw_str.len() >= 2 && raw_str.as_bytes()[1] == b':' {
        bail!("更新包包含非法驱动器前缀路径: {}", raw_str);
    }
    // Normalize backslashes as separators so Windows-style traversal payloads (e.g. `..\evil`)
    // are rejected uniformly on Unix hosts as well.
    let normalized_str = raw_str.replace('\\', "/");
    let mut clean = PathBuf::new();
    for component in Path::new(&normalized_str).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(seg) => clean.push(seg),
            Component::ParentDir => {
                bail!("更新包包含非法路径穿越 (..): {}", raw_str);
            }
            Component::RootDir | Component::Prefix(_) => {
                bail!("更新包包含非法绝对路径: {}", raw_str);
            }
        }
    }
    if clean.as_os_str().is_empty() {
        bail!("更新包包含空目标路径: {}", raw_str);
    }
    Ok(clean)
}

fn copy_bounded_file<R: Read>(
    reader: R,
    dest_path: &Path,
    remaining_budget: u64,
    max_total_bytes: u64,
) -> Result<u64> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = std::fs::File::create(dest_path)
        .with_context(|| format!("创建解压目标文件失败: {}", dest_path.display()))?;
    let mut limited = reader.take(remaining_budget.saturating_add(1));
    let written = io::copy(&mut limited, &mut out)
        .with_context(|| format!("写入解压文件失败: {}", dest_path.display()))?;
    if written > remaining_budget {
        drop(out);
        let _ = std::fs::remove_file(dest_path);
        bail!("更新包解压总大小超过上限 {} 字节", max_total_bytes);
    }
    out.flush()?;
    Ok(written)
}

fn extract_tar_gz_safely(
    archive_path: &Path,
    extract_dir: &Path,
    max_total_bytes: u64,
) -> Result<()> {
    let file = std::fs::File::open(archive_path)
        .with_context(|| format!("打开 tar.gz 更新包失败: {}", archive_path.display()))?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);
    let mut total_extracted = 0u64;

    for entry_res in archive.entries().context("读取 tar.gz 更新包条目失败")? {
        let entry = entry_res.context("解析 tar.gz 条目失败")?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            bail!("更新包包含禁止的符号链接或硬链接条目");
        }
        if entry_type.is_fifo()
            || entry_type.is_block_special()
            || entry_type.is_character_special()
        {
            bail!("更新包包含禁止的特殊设备条目");
        }
        let raw_path = entry.path().context("读取 tar.gz 条目路径失败")?;
        if entry_type.is_dir() && raw_path == Path::new(".") {
            continue;
        }
        let rel_path = validate_archive_entry_path(&raw_path)?;
        let out_path = extract_dir.join(&rel_path);

        if entry_type.is_dir() {
            std::fs::create_dir_all(&out_path)?;
            continue;
        }
        if !entry_type.is_file() {
            continue;
        }

        let remaining = max_total_bytes.saturating_sub(total_extracted);
        let declared_size = entry.header().size().unwrap_or(0);
        if declared_size > remaining {
            bail!("更新包解压总大小超过上限 {} 字节", max_total_bytes);
        }
        let written = copy_bounded_file(entry, &out_path, remaining, max_total_bytes)?;
        total_extracted = total_extracted.saturating_add(written);
    }
    Ok(())
}

fn extract_zip_safely(archive_path: &Path, extract_dir: &Path, max_total_bytes: u64) -> Result<()> {
    let file = std::fs::File::open(archive_path)
        .with_context(|| format!("打开 zip 更新包失败: {}", archive_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("解析 zip 更新包失败")?;
    let mut total_extracted = 0u64;

    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .with_context(|| format!("读取 zip 条目 #{} 失败", idx))?;
        let entry_name = entry
            .name()
            .with_context(|| format!("读取 zip 条目 #{} 名称失败", idx))?
            .into_owned();
        let is_unix_symlink = entry
            .unix_mode()
            .is_some_and(|mode| (mode & 0o170000) == 0o120000);
        if entry.is_symlink() || is_unix_symlink {
            bail!("更新包包含禁止的符号链接条目: {}", entry_name);
        }
        if entry.enclosed_name().is_none() {
            bail!("更新包包含非法路径: {}", entry_name);
        }
        let rel_path = validate_archive_entry_path(Path::new(&entry_name))?;
        let out_path = extract_dir.join(&rel_path);

        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
            continue;
        }
        let remaining = max_total_bytes.saturating_sub(total_extracted);
        if entry.size() > remaining {
            bail!("更新包解压总大小超过上限 {} 字节", max_total_bytes);
        }
        let written = copy_bounded_file(entry, &out_path, remaining, max_total_bytes)?;
        total_extracted = total_extracted.saturating_add(written);
    }
    Ok(())
}

fn is_regular_non_symlink_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

pub(crate) fn extract_binary_from_archive_with_limit(
    archive_path: &Path,
    extract_dir: &Path,
    binary_name: &str,
    max_output_bytes: u64,
) -> Result<PathBuf> {
    std::fs::create_dir_all(extract_dir)?;
    let archive_name = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    if archive_name.ends_with(".tar.gz") {
        extract_tar_gz_safely(archive_path, extract_dir, max_output_bytes)?;
    } else if archive_name.ends_with(".zip") {
        extract_zip_safely(archive_path, extract_dir, max_output_bytes)?;
    } else {
        bail!("不支持的更新包格式: {}", archive_name);
    }

    let direct = extract_dir.join(binary_name);
    if is_regular_non_symlink_file(&direct) {
        return Ok(direct);
    }
    for entry in walkdir::WalkDir::new(extract_dir)
        .max_depth(3)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if entry.file_type().is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(binary_name))
            && is_regular_non_symlink_file(entry.path())
        {
            return Ok(entry.into_path());
        }
    }
    bail!("更新包中未找到可执行文件 {}", binary_name)
}

fn extract_binary_from_archive(
    archive_path: &Path,
    extract_dir: &Path,
    binary_name: &str,
) -> Result<PathBuf> {
    extract_binary_from_archive_with_limit(
        archive_path,
        extract_dir,
        binary_name,
        MAX_EXTRACTED_BINARY_BYTES,
    )
}

fn copy_and_sync_file(src: &Path, dest: &Path) -> io::Result<()> {
    let mut reader = std::fs::File::open(src)?;
    let mut writer = std::fs::File::create(dest)?;
    io::copy(&mut reader, &mut writer)?;
    writer.flush()?;
    writer.sync_all()?;
    Ok(())
}

#[cfg(any(windows, test))]
fn is_transient_rename_lock_error(err: &io::Error) -> bool {
    if matches!(
        err.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock
    ) {
        return true;
    }
    // Windows ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
    matches!(err.raw_os_error(), Some(5 | 32 | 33))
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
                std::fs::rename,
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
    let sums_text =
        download_text_with_limit(sums_resp, MAX_CHECKSUMS_BYTES, "SHA256SUMS.txt").await?;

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

    let safe_asset_name = Path::new(asset_name)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .ok_or_else(|| anyhow!("无效的更新包文件名: {}", asset_name))?
        .to_string();

    let tmp_dir = std::env::temp_dir().join(format!(
        "{}{}",
        SELF_UPDATE_TEMP_DIR_PREFIX,
        uuid::Uuid::new_v4().simple()
    ));
    tokio::fs::create_dir_all(&tmp_dir)
        .await
        .with_context(|| format!("创建更新临时目录失败: {}", tmp_dir.display()))?;

    let archive_path = tmp_dir.join(&safe_asset_name);
    let download_and_verify = async {
        let actual_hex = download_file_with_sha256(
            asset_resp,
            &archive_path,
            MAX_ARCHIVE_BYTES,
            &format!("更新包 {}", asset_name),
        )
        .await?;
        verify_sha256_hex(&sums_text, asset_name, &actual_hex)?;
        Ok::<(), anyhow::Error>(())
    }
    .await;

    if let Err(err) = download_and_verify {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        return Err(err);
    }

    let binary_name_owned = binary_name.to_string();
    let exe_clone = current_exe.clone();
    let tmp_dir_for_blocking = tmp_dir.clone();
    let swap_res = tokio::task::spawn_blocking(move || -> Result<()> {
        let extract_dir = tmp_dir_for_blocking.join("extracted");
        let new_bin = extract_binary_from_archive(&archive_path, &extract_dir, &binary_name_owned)?;
        replace_executable_atomically(&exe_clone, &new_bin)?;
        Ok(())
    })
    .await
    .map_err(|e| anyhow!("二进制替换任务异常中断: {}", e))?;

    let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
    swap_res?;

    Ok(format!(
        "已完成 SHA-256 校验并替换二进制文件（{}），服务即将优雅退出以便由进程守护自动拉起新版本",
        current_exe.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cleanup_stale_update_artifacts_removes_only_updater_leftovers() {
        let tmp = tempfile::tempdir().unwrap();
        let bin_dir = tmp.path().join("bin");
        let temp_root = tmp.path().join("tmp");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&temp_root).unwrap();

        let exe = bin_dir.join("strmflow");
        let staged = bin_dir.join(".strmflow.update.tmp");
        let backup = bin_dir.join("strmflow.bak");
        let unrelated_bin_file = bin_dir.join("config.toml");
        std::fs::write(&exe, b"bin").unwrap();
        std::fs::write(&staged, b"staged").unwrap();
        std::fs::write(&backup, b"bak").unwrap();
        std::fs::write(&unrelated_bin_file, b"keep").unwrap();

        let stale_dir = temp_root.join(format!("{}abc123", SELF_UPDATE_TEMP_DIR_PREFIX));
        let keep_dir = temp_root.join("other-temp-dir");
        std::fs::create_dir_all(stale_dir.join("extracted")).unwrap();
        std::fs::write(stale_dir.join("extracted/strmflow"), b"old").unwrap();
        std::fs::create_dir_all(&keep_dir).unwrap();
        std::fs::write(keep_dir.join("keep.txt"), b"keep").unwrap();

        let report = cleanup_stale_update_artifacts_in(Some(&exe), &temp_root);
        assert_eq!(report.removed_files, 2);
        assert_eq!(report.removed_dirs, 1);

        assert!(exe.exists());
        assert!(unrelated_bin_file.exists());
        assert!(!staged.exists());
        assert!(!backup.exists());
        assert!(!stale_dir.exists());
        assert!(keep_dir.join("keep.txt").exists());
    }
}
