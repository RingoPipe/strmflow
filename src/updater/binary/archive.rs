use anyhow::{anyhow, bail, Context, Result};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

pub(super) const MAX_EXTRACTED_BINARY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 1024;

fn validate_archive_entry_path(raw: &Path) -> Result<PathBuf> {
    let raw_str = raw
        .to_str()
        .ok_or_else(|| anyhow!("更新包包含无效的 UTF-8 文件路径"))?;
    if raw_str.is_empty() || raw_str.contains('\0') || raw_str.chars().any(|c| c.is_control()) {
        bail!("更新包包含非法空路径、NUL 字节或控制字符");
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
    let mut entry_count = 0usize;

    for entry_res in archive.entries().context("读取 tar.gz 更新包条目失败")? {
        entry_count += 1;
        if entry_count > MAX_ARCHIVE_ENTRIES {
            bail!("更新包条目数量超过上限 {}", MAX_ARCHIVE_ENTRIES);
        }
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
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        bail!("更新包条目数量超过上限 {}", MAX_ARCHIVE_ENTRIES);
    }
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
            .is_some_and(|mode| (mode & 0o170_000) == 0o120_000);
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

pub(super) fn is_single_safe_filename(name: &str) -> bool {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', ':', '\0'])
        || name.chars().any(|c| c.is_control())
    {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    )
}

pub(crate) fn extract_binary_from_archive_with_limit(
    archive_path: &Path,
    extract_dir: &Path,
    binary_name: &str,
    max_output_bytes: u64,
) -> Result<PathBuf> {
    if !is_single_safe_filename(binary_name) {
        bail!("无效的目标可执行文件名: {}", binary_name);
    }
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

pub(super) fn extract_binary_from_archive(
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
