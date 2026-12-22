use crate::outbound::OutboundPolicy;
use anyhow::{anyhow, bail, Context, Result};
use futures::StreamExt;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

pub(crate) const MAX_CHECKSUMS_BYTES: usize = 64 * 1024;
pub(crate) const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_EXTRACTED_BINARY_BYTES: u64 = 256 * 1024 * 1024;
const SMOKE_TEST_TIMEOUT: Duration = Duration::from_secs(10);
const SMOKE_TEST_POLL_INTERVAL: Duration = Duration::from_millis(25);
const STALE_BACKUP_CLEANUP_ATTEMPTS: usize = 10;
const STALE_BACKUP_CLEANUP_RETRY_DELAY: Duration = Duration::from_millis(500);
pub const SELF_UPDATE_TEMP_DIR_PREFIX: &str = "strmflow-self-update-";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UpdaterCleanupReport {
    pub removed_files: usize,
    pub removed_dirs: usize,
}

fn cleanup_stale_update_artifacts_impl(
    exe_path: Option<&Path>,
    temp_dir: &Path,
    remove_backup: bool,
) -> UpdaterCleanupReport {
    let mut report = UpdaterCleanupReport::default();

    if let Some(exe) = exe_path {
        if let (Some(parent), Some(file_name)) =
            (exe.parent(), exe.file_name().and_then(|s| s.to_str()))
        {
            let mut candidates = Vec::with_capacity(2);
            candidates.push(parent.join(format!(".{}.update.tmp", file_name)));
            if remove_backup {
                candidates.push(parent.join(format!("{}.bak", file_name)));
            }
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

/// Best-effort cleanup of stale updater artifacts beside `exe_path` (`<exe>.bak`,
/// `.<exe>.update.tmp`) and leftover `strmflow-self-update-*` folders inside `temp_dir`.
pub fn cleanup_stale_update_artifacts_in(
    exe_path: Option<&Path>,
    temp_dir: &Path,
) -> UpdaterCleanupReport {
    cleanup_stale_update_artifacts_impl(exe_path, temp_dir, true)
}

/// Best-effort startup cleanup for stale native-binary self-update leftovers (`.update.tmp`
/// and `strmflow-self-update-*` temp directories). Stale `<exe>.bak` files are cleaned up
/// asynchronously via `spawn_stale_backup_cleanup` after the server binds so Windows does not
/// log a spurious synchronous warning while the previous process is still exiting.
pub fn cleanup_stale_update_artifacts() -> UpdaterCleanupReport {
    let current_exe = resolve_canonical_current_exe()
        .ok()
        .or_else(|| std::env::current_exe().ok());
    let temp_dir = std::env::temp_dir();
    cleanup_stale_update_artifacts_impl(current_exe.as_deref(), &temp_dir, false)
}

#[cfg(windows)]
const WINDOWS_ROLLBACK_MAX_ATTEMPTS: usize = 5;
#[cfg(windows)]
const WINDOWS_ROLLBACK_RETRY_DELAY: Duration = Duration::from_millis(100);

/// Returns the preferred (and legacy fallback) GitHub Release archive suffixes plus the
/// extracted binary filename for the given Rust `std::env::consts::{OS, ARCH}` pair.
pub fn release_asset_spec_for(
    os: &str,
    arch: &str,
) -> Option<(&'static [&'static str], &'static str)> {
    match (os, arch) {
        ("linux", "x86_64") => Some((
            &["-linux-amd64.tar.gz", "-x86_64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        )),
        ("linux", "aarch64") => Some((
            &["-linux-arm64.tar.gz", "-aarch64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        )),
        ("windows", "x86_64") => Some((
            &["-windows-amd64.zip", "-x86_64-pc-windows-msvc.zip"],
            "strmflow.exe",
        )),
        ("macos", "aarch64") => Some((
            &["-macos-arm64.tar.gz", "-aarch64-apple-darwin.tar.gz"],
            "strmflow",
        )),
        ("macos", "x86_64") => Some((
            &["-macos-amd64.tar.gz", "-x86_64-apple-darwin.tar.gz"],
            "strmflow",
        )),
        _ => None,
    }
}

/// Returns the preferred (and legacy fallback) GitHub Release archive suffixes plus the
/// extracted binary filename for the current OS/architecture.
pub fn current_release_asset_spec() -> Option<(&'static [&'static str], &'static str)> {
    release_asset_spec_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Verifies a precomputed lowercase SHA-256 hex digest against the matching `filename` entry
/// in `SHA256SUMS.txt`.
pub(crate) fn verify_sha256_hex(sums_text: &str, filename: &str, actual_hex: &str) -> Result<()> {
    let expected = sums_text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?.trim();
        let name = parts
            .next()?
            .trim()
            .trim_start_matches('*')
            .trim_start_matches("./");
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

#[derive(Clone, Copy)]
pub struct BinaryUpdateSpec<'a> {
    pub asset_name: &'a str,
    pub asset_url: &'a str,
    pub checksums_url: &'a str,
    pub binary_name: &'a str,
}

async fn wait_shutdown_signal(shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>) {
    match shutdown_rx.as_mut() {
        Some(rx) => {
            if *rx.borrow() {
                return;
            }
            loop {
                if rx.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
                if *rx.borrow() {
                    return;
                }
            }
        }
        None => std::future::pending::<()>().await,
    }
}

struct TempFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

struct TempDirGuard {
    path: PathBuf,
    armed: bool,
}

impl TempDirGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let path = std::mem::take(&mut self.path);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(move || {
                let _ = std::fs::remove_dir_all(&path);
            });
        } else {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

struct SyncTempDirGuard(PathBuf);

impl Drop for SyncTempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
pub(crate) async fn download_text_with_limit(
    resp: reqwest::Response,
    max_bytes: usize,
    label: &str,
) -> Result<String> {
    download_text_with_limit_cancellable(resp, max_bytes, label, &mut None).await
}

async fn download_text_with_limit_cancellable(
    resp: reqwest::Response,
    max_bytes: usize,
    label: &str,
    shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<String> {
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes as u64 {
            bail!("{} 大小 {} 字节超过上限 {} 字节", label, cl, max_bytes);
        }
    }
    let mut buf = Vec::new();
    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            biased;
            _ = wait_shutdown_signal(shutdown_rx) => {
                bail!("服务正在关闭，已取消下载 {}", label);
            }
            chunk = stream.next() => chunk,
        };
        let Some(chunk) = next else {
            break;
        };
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

#[cfg(test)]
pub(crate) async fn download_file_with_sha256(
    resp: reqwest::Response,
    dest_path: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<String> {
    download_file_with_sha256_cancellable(resp, dest_path, max_bytes, label, &mut None).await
}

async fn download_file_with_sha256_cancellable(
    resp: reqwest::Response,
    dest_path: &Path,
    max_bytes: u64,
    label: &str,
    shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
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
    loop {
        let next = tokio::select! {
            biased;
            _ = wait_shutdown_signal(shutdown_rx) => {
                bail!("服务正在关闭，已取消下载 {}", label);
            }
            chunk = stream.next() => chunk,
        };
        let Some(chunk) = next else {
            break;
        };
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

fn copy_reader_to_synced_file<R: Read>(reader: &mut R, dest: &Path) -> io::Result<()> {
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

fn is_transient_rename_lock_error(err: &io::Error) -> bool {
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

/// Spawns a best-effort background task to remove any leftover `.bak` file from a prior update.
/// Retries briefly on transient permission/sharing errors (e.g. while the previous Windows
/// process finishes exiting).
pub fn spawn_stale_backup_cleanup(target_exe: PathBuf) {
    tokio::spawn(async move {
        for attempt in 0..STALE_BACKUP_CLEANUP_ATTEMPTS {
            let exe = target_exe.clone();
            let res = tokio::task::spawn_blocking(move || cleanup_stale_backup(&exe)).await;
            match res {
                Ok(Ok(true)) => {
                    tracing::info!(
                        exe = %target_exe.display(),
                        "Cleaned up stale self-update .bak backup file"
                    );
                    return;
                }
                Ok(Ok(false)) => return,
                Ok(Err(err)) => {
                    let retryable = is_transient_rename_lock_error(&err);
                    if !retryable || attempt + 1 >= STALE_BACKUP_CLEANUP_ATTEMPTS {
                        tracing::debug!(
                            exe = %target_exe.display(),
                            error = %err,
                            "Unable to remove stale self-update .bak backup file"
                        );
                        return;
                    }
                }
                Err(_) => return,
            }
            tokio::time::sleep(STALE_BACKUP_CLEANUP_RETRY_DELAY).await;
        }
    });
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

pub async fn apply_native_binary_update(
    client: &reqwest::Client,
    policy: &OutboundPolicy,
    asset_name: &str,
    asset_url: &str,
    checksums_url: &str,
    binary_name: &str,
) -> Result<String> {
    apply_native_binary_update_with_cancel(
        client,
        policy,
        BinaryUpdateSpec {
            asset_name,
            asset_url,
            checksums_url,
            binary_name,
        },
        None,
    )
    .await
}

pub async fn apply_native_binary_update_with_cancel(
    client: &reqwest::Client,
    policy: &OutboundPolicy,
    spec: BinaryUpdateSpec<'_>,
    mut shutdown_rx: Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<String> {
    let BinaryUpdateSpec {
        asset_name,
        asset_url,
        checksums_url,
        binary_name,
    } = spec;
    if shutdown_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
        bail!("服务正在关闭，已取消二进制自更新");
    }
    let started = Instant::now();
    tracing::info!(
        component = "binary_updater",
        stage = "start",
        asset_name = %asset_name,
        "Starting native binary self-update"
    );

    let validated_checksums_url = policy
        .validate_url(checksums_url)
        .map_err(|e| anyhow!("SHA256SUMS.txt 下载地址无效: {}", e))?;
    let validated_asset_url = policy
        .validate_url(asset_url)
        .map_err(|e| anyhow!("更新包 {} 下载地址无效: {}", asset_name, e))?;

    let current_exe = resolve_canonical_current_exe()?;

    let sums_resp = tokio::select! {
        biased;
        _ = wait_shutdown_signal(&mut shutdown_rx) => {
            bail!("服务正在关闭，已取消二进制自更新");
        }
        res = client.get(validated_checksums_url).send() => {
            res.map_err(|e| super::format_request_error("下载 SHA256SUMS.txt 失败", e))?
        }
    };
    if !sums_resp.status().is_success() {
        bail!(
            "下载 SHA256SUMS.txt 失败 (HTTP {})",
            sums_resp.status().as_u16()
        );
    }
    let sums_text = download_text_with_limit_cancellable(
        sums_resp,
        MAX_CHECKSUMS_BYTES,
        "SHA256SUMS.txt",
        &mut shutdown_rx,
    )
    .await?;

    let asset_resp = tokio::select! {
        biased;
        _ = wait_shutdown_signal(&mut shutdown_rx) => {
            bail!("服务正在关闭，已取消二进制自更新");
        }
        res = client.get(validated_asset_url).send() => {
            res.map_err(|e| {
                super::format_request_error(&format!("下载更新包 {} 失败", asset_name), e)
            })?
        }
    };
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
    let mut tmp_dir_guard = TempDirGuard::new(tmp_dir.clone());

    let archive_path = tmp_dir.join(&safe_asset_name);
    let download_and_verify = async {
        let actual_hex = download_file_with_sha256_cancellable(
            asset_resp,
            &archive_path,
            MAX_ARCHIVE_BYTES,
            &format!("更新包 {}", asset_name),
            &mut shutdown_rx,
        )
        .await?;
        verify_sha256_hex(&sums_text, asset_name, &actual_hex)?;
        Ok::<(), anyhow::Error>(())
    }
    .await;

    if let Err(err) = download_and_verify {
        tracing::warn!(
            component = "binary_updater",
            stage = "download_and_verify",
            asset_name = %asset_name,
            duration_ms = started.elapsed().as_millis() as u64,
            error = %err,
            "Native binary download or SHA-256 verification failed"
        );
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        tmp_dir_guard.disarm();
        return Err(err);
    }

    if shutdown_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        tmp_dir_guard.disarm();
        bail!("服务正在关闭，已取消二进制自更新");
    }

    // Transfer temp-dir cleanup ownership into the blocking task so dropping the outer
    // future cannot delete tmp_dir concurrently with extraction, smoke test, or swap.
    let blocking_dir_guard = SyncTempDirGuard(tmp_dir.clone());
    tmp_dir_guard.disarm();

    let binary_name_owned = binary_name.to_string();
    let exe_clone = current_exe.clone();
    let swap_res = tokio::task::spawn_blocking(move || -> Result<()> {
        let _blocking_dir_guard = blocking_dir_guard;
        let extract_dir = tmp_dir.join("extracted");
        let new_bin = extract_binary_from_archive(&archive_path, &extract_dir, &binary_name_owned)?;
        let version_line = smoke_test_binary(&new_bin)?;
        tracing::info!(
            component = "binary_updater",
            stage = "smoke_test",
            binary = %new_bin.display(),
            version_output = %version_line,
            "Verified extracted binary with --version smoke test"
        );
        replace_executable_atomically(&exe_clone, &new_bin)?;
        Ok(())
    })
    .await
    .map_err(|e| anyhow!("二进制替换任务异常中断: {}", e))?;

    if let Err(err) = swap_res {
        tracing::warn!(
            component = "binary_updater",
            stage = "replace_binary",
            asset_name = %asset_name,
            duration_ms = started.elapsed().as_millis() as u64,
            error = %err,
            "Native binary extraction, smoke test, or atomic swap failed"
        );
        return Err(err);
    }

    tracing::info!(
        component = "binary_updater",
        stage = "completed",
        asset_name = %asset_name,
        target_exe = %current_exe.display(),
        duration_ms = started.elapsed().as_millis() as u64,
        "Replaced native binary after SHA-256 and smoke test verification"
    );

    Ok(format!(
        "已完成 SHA-256 校验与自检并替换二进制文件（{}），服务即将优雅重启切换至新版本",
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

    #[test]
    fn test_cleanup_stale_update_artifacts_without_backup_preserves_bak_for_retry_path() {
        let tmp = tempfile::tempdir().unwrap();
        let bin_dir = tmp.path().join("bin");
        let temp_root = tmp.path().join("tmp");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&temp_root).unwrap();

        let exe = bin_dir.join("strmflow");
        let staged = bin_dir.join(".strmflow.update.tmp");
        let backup = bin_dir.join("strmflow.bak");
        std::fs::write(&exe, b"bin").unwrap();
        std::fs::write(&staged, b"staged").unwrap();
        std::fs::write(&backup, b"bak").unwrap();

        let stale_dir = temp_root.join(format!("{}def456", SELF_UPDATE_TEMP_DIR_PREFIX));
        std::fs::create_dir_all(&stale_dir).unwrap();

        let report = cleanup_stale_update_artifacts_impl(Some(&exe), &temp_root, false);
        assert_eq!(report.removed_files, 1);
        assert_eq!(report.removed_dirs, 1);
        assert!(!staged.exists());
        assert!(!stale_dir.exists());
        assert!(backup.exists());
    }

    #[test]
    fn test_is_transient_rename_lock_error_recognizes_windows_sharing_and_lock_codes() {
        assert!(is_transient_rename_lock_error(&io::Error::new(
            io::ErrorKind::PermissionDenied,
            "denied",
        )));
        assert!(is_transient_rename_lock_error(&io::Error::new(
            io::ErrorKind::WouldBlock,
            "would block",
        )));
        assert!(is_transient_rename_lock_error(
            &io::Error::from_raw_os_error(5)
        ));
        assert!(is_transient_rename_lock_error(
            &io::Error::from_raw_os_error(32)
        ));
        assert!(is_transient_rename_lock_error(
            &io::Error::from_raw_os_error(33)
        ));
        assert!(!is_transient_rename_lock_error(&io::Error::new(
            io::ErrorKind::NotFound,
            "missing",
        )));
    }

    #[test]
    fn test_copy_reader_to_synced_file_unlinks_partial_dest_on_read_error() {
        struct FailingReader {
            wrote_once: bool,
        }
        impl Read for FailingReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if !self.wrote_once {
                    self.wrote_once = true;
                    let chunk = b"partial-binary-bytes";
                    let n = chunk.len().min(buf.len());
                    buf[..n].copy_from_slice(&chunk[..n]);
                    return Ok(n);
                }
                Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "injected read fault",
                ))
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join(".strmflow.update.tmp");
        let mut reader = FailingReader { wrote_once: false };
        let err = copy_reader_to_synced_file(&mut reader, &dest)
            .expect_err("failing reader must return an io error");
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
        assert!(
            !dest.exists(),
            "TempFileGuard must unlink partial destination file on copy failure"
        );
    }

    #[tokio::test]
    async fn test_temp_dir_guard_drop_removes_dir_inside_tokio_runtime() {
        let tmp = tempfile::tempdir().unwrap();
        let work_dir = tmp.path().join("strmflow-self-update-drop-test");
        std::fs::create_dir_all(&work_dir).unwrap();
        std::fs::write(work_dir.join("archive.tar.gz"), b"partial").unwrap();

        {
            let _guard = TempDirGuard::new(work_dir.clone());
        }

        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while work_dir.exists() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        assert!(
            !work_dir.exists(),
            "TempDirGuard drop must asynchronously clean up temp directory"
        );
    }

    #[test]
    fn test_sync_temp_dir_guard_removes_directory_on_drop() {
        let root = tempfile::tempdir().unwrap();
        let work_dir = root.path().join("strmflow-self-update-sync-drop-test");
        std::fs::create_dir_all(&work_dir).unwrap();
        std::fs::write(work_dir.join("archive.tar.gz"), b"payload").unwrap();

        {
            let _guard = SyncTempDirGuard(work_dir.clone());
            assert!(work_dir.exists());
        }

        assert!(
            !work_dir.exists(),
            "SyncTempDirGuard drop must synchronously clean up temp directory"
        );
    }

    #[tokio::test]
    async fn test_apply_native_binary_update_with_cancel_aborts_on_shutdown() {
        use axum::body::Body;
        use axum::routing::get;
        use axum::Router;
        use std::sync::Arc;

        let asset_started = Arc::new(tokio::sync::Notify::new());
        let asset_started_srv = Arc::clone(&asset_started);
        let app = Router::new()
            .route(
                "/SHA256SUMS.txt",
                get(|| async {
                    "0000000000000000000000000000000000000000000000000000000000000000  strmflow-test.tar.gz\n"
                }),
            )
            .route(
                "/strmflow-test.tar.gz",
                get(move || {
                    let notify = Arc::clone(&asset_started_srv);
                    async move {
                        let (tx, rx) = tokio::sync::mpsc::channel::<
                            std::result::Result<axum::body::Bytes, io::Error>,
                        >(2);
                        tokio::spawn(async move {
                            let _ = tx.send(Ok(axum::body::Bytes::from_static(b"chunk-1"))).await;
                            notify.notify_one();
                            tokio::time::sleep(Duration::from_secs(30)).await;
                            let _ = tx.send(Ok(axum::body::Bytes::from_static(b"chunk-2"))).await;
                        });
                        Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let asset_started_c = Arc::clone(&asset_started);
        tokio::spawn(async move {
            asset_started_c.notified().await;
            let _ = shutdown_tx.send(true);
        });

        let client = reqwest::Client::new();
        let policy = OutboundPolicy::from_options(false, &[]);
        let asset_url = format!("http://{}/strmflow-test.tar.gz", addr);
        let checksums_url = format!("http://{}/SHA256SUMS.txt", addr);
        let started = Instant::now();
        let err = apply_native_binary_update_with_cancel(
            &client,
            &policy,
            BinaryUpdateSpec {
                asset_name: "strmflow-test.tar.gz",
                asset_url: &asset_url,
                checksums_url: &checksums_url,
                binary_name: "strmflow",
            },
            Some(shutdown_rx),
        )
        .await
        .expect_err("shutdown signal must abort binary download");

        assert!(
            err.to_string().contains("服务正在关闭"),
            "unexpected error: {}",
            err
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "shutdown must abort stalled binary download promptly (elapsed {:?})",
            started.elapsed()
        );
    }
}
