use super::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs, run_blocking_fs_cancellable, BlockingFsTier,
};
use super::security::{
    collect_allowed_local_roots, is_direct_symlink, resolve_allowed_existing_path_with_roots,
};
use super::types::{FmDownloadArchiveReq, FmDownloadQuery};
use super::{ensure_cloud_node_belongs_to_drive, validate_cloud_id};
use crate::engine::SyncCoordinator;
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::{anyhow, bail, Result};
use axum::body::{Body, Bytes};
use axum::http::StatusCode;
use crc32fast::Hasher as Crc32Hasher;
use flate2::write::{DeflateEncoder, GzEncoder};
use flate2::Compression;
use futures::StreamExt;
use std::collections::{HashSet, VecDeque};
use std::io::{SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::mpsc;
use walkdir::WalkDir;

const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;
const MAX_ARCHIVE_FILES: usize = 2000;
const MAX_ARCHIVE_FOLDERS: usize = 4096;
const ZIP64_THRESHOLD_BYTES: u64 = (u32::MAX as u64) - 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FmArchiveFormat {
    Zip,
    ZipStore,
    TarGz,
    Tar,
}

impl FmArchiveFormat {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "zip" | "zip_deflate" | "zip-deflate" => Ok(Self::Zip),
            "zip_store" | "zip-store" | "store" => Ok(Self::ZipStore),
            "tar_gz" | "tar.gz" | "tgz" | "gzip" => Ok(Self::TarGz),
            "tar" => Ok(Self::Tar),
            other => bail!(
                "不支持的压缩格式 '{}'（支持 zip / zip_store / tar_gz / tar）",
                other
            ),
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::ZipStore => "zip_store",
            Self::TarGz => "tar_gz",
            Self::Tar => "tar",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Zip | Self::ZipStore => "zip",
            Self::TarGz => "tar.gz",
            Self::Tar => "tar",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Zip | Self::ZipStore => "application/zip",
            Self::TarGz => "application/gzip",
            Self::Tar => "application/x-tar",
        }
    }
}

pub struct FmDownloadStream {
    pub body: Body,
    pub filename: String,
    pub content_type: String,
    pub content_length: Option<u64>,
    pub status: StatusCode,
    pub content_range: Option<String>,
    pub accept_ranges: bool,
}

#[derive(Debug, Clone)]
enum ArchiveSourceEntry {
    Local {
        archive_path: String,
        disk_path: PathBuf,
        size: u64,
    },
    Cloud {
        archive_path: String,
        node_id: String,
        size: u64,
    },
}

fn is_precompressed_media_ext(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "mkv"
            | "mp4"
            | "m4v"
            | "ts"
            | "m2ts"
            | "webm"
            | "mov"
            | "avi"
            | "flv"
            | "wmv"
            | "mp3"
            | "aac"
            | "flac"
            | "m4a"
            | "opus"
            | "ogg"
            | "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "gif"
            | "avif"
            | "zip"
            | "rar"
            | "7z"
            | "gz"
            | "xz"
            | "zst"
    )
}

fn round_up_512(n: u64) -> u64 {
    let rem = n % 512;
    if rem == 0 {
        n
    } else {
        n.saturating_add(512 - rem)
    }
}

fn should_use_zip64(entries: &[ArchiveSourceEntry]) -> bool {
    if entries.len() >= u16::MAX as usize {
        return true;
    }
    let mut est: u64 = 22;
    for entry in entries {
        let (name_len, size) = match entry {
            ArchiveSourceEntry::Local {
                archive_path, size, ..
            }
            | ArchiveSourceEntry::Cloud {
                archive_path, size, ..
            } => (archive_path.len() as u64, *size),
        };
        if size >= u32::MAX as u64 {
            return true;
        }
        est = est
            .saturating_add(30)
            .saturating_add(name_len)
            .saturating_add(size)
            .saturating_add(16)
            .saturating_add(46)
            .saturating_add(name_len);
        if est >= ZIP64_THRESHOLD_BYTES {
            return true;
        }
    }
    false
}

fn compute_exact_archive_size(
    format: FmArchiveFormat,
    entries: &[ArchiveSourceEntry],
    use_zip64: bool,
) -> Option<u64> {
    match format {
        FmArchiveFormat::ZipStore => {
            let mut total: u64 = if use_zip64 { 98 } else { 22 };
            let per_entry_fixed: u64 = if use_zip64 { 148 } else { 92 };
            for entry in entries {
                let (name_len, size) = match entry {
                    ArchiveSourceEntry::Local {
                        archive_path, size, ..
                    }
                    | ArchiveSourceEntry::Cloud {
                        archive_path, size, ..
                    } => (archive_path.len() as u64, *size),
                };
                total = total
                    .checked_add(per_entry_fixed)?
                    .checked_add(name_len)?
                    .checked_add(name_len)?
                    .checked_add(size)?;
            }
            Some(total)
        }
        FmArchiveFormat::Tar => {
            let mut total: u64 = 1024;
            for entry in entries {
                let (name_len, size) = match entry {
                    ArchiveSourceEntry::Local {
                        archive_path, size, ..
                    }
                    | ArchiveSourceEntry::Cloud {
                        archive_path, size, ..
                    } => (archive_path.len() as u64, *size),
                };
                if name_len > 100 {
                    total = total
                        .checked_add(512)?
                        .checked_add(round_up_512(name_len.checked_add(1)?))?;
                }
                total = total.checked_add(512)?.checked_add(round_up_512(size))?;
            }
            Some(total)
        }
        FmArchiveFormat::Zip | FmArchiveFormat::TarGz => None,
    }
}

fn parse_single_byte_range(raw: &str, total_size: u64) -> Option<(u64, u64)> {
    if total_size == 0 {
        return None;
    }
    let spec = raw.trim().strip_prefix("bytes=")?.trim();
    if spec.is_empty() || spec.contains(',') {
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_size.saturating_sub(suffix);
        return Some((start, total_size - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total_size {
        return None;
    }
    let end = if end_s.is_empty() {
        total_size - 1
    } else {
        let parsed: u64 = end_s.parse().ok()?;
        parsed.min(total_size - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn sanitize_passthrough_range(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let spec = trimmed.strip_prefix("bytes=")?;
    if spec.is_empty() || spec.contains(',') || spec.len() > 48 {
        return None;
    }
    let (start_str, end_str) = spec.split_once('-')?;
    if end_str.contains('-') {
        return None;
    }
    if start_str.is_empty() {
        let suffix: u64 = end_str.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        return Some(trimmed);
    }
    let start: u64 = start_str.parse().ok()?;
    if !end_str.is_empty() {
        let end: u64 = end_str.parse().ok()?;
        if end < start {
            return None;
        }
    }
    Some(trimmed)
}

#[derive(Debug, Clone)]
pub struct PreparedArchivePlan {
    pub filename: String,
    pub format: FmArchiveFormat,
    pub file_count: usize,
    pub total_bytes: u64,
    use_zip64: bool,
    created_mtime: u64,
    cloud_ctx: Option<(DriveRecord, GoogleAccount)>,
    entries: Vec<ArchiveSourceEntry>,
}

fn sanitize_archive_base_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() {
        "strmflow-download".to_string()
    } else {
        trimmed.chars().take(80).collect()
    }
}

fn sanitize_entry_rel_path(raw: &str) -> String {
    const MAX_ARCHIVE_PATH_BYTES: usize = 1024;
    let norm = raw.replace('\\', "/");
    let mut parts: Vec<String> = Vec::new();
    for seg in norm.split('/') {
        let clean: String = seg.chars().filter(|c| !c.is_control()).collect();
        let mut s = clean.trim();
        while s.len() >= 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':' {
            s = s[2..].trim_start_matches(['/', '\\']).trim();
        }
        if s.is_empty() || s == "." || s == ".." {
            continue;
        }
        parts.push(s.to_string());
    }
    if parts.is_empty() {
        return "file".to_string();
    }
    let mut joined = parts.join("/");
    if joined.len() > MAX_ARCHIVE_PATH_BYTES {
        let leaf = parts.last().map(String::as_str).unwrap_or("file");
        let mut leaf_trimmed = String::new();
        for ch in leaf.chars() {
            if leaf_trimmed.len() + ch.len_utf8() > 240 {
                break;
            }
            leaf_trimmed.push(ch);
        }
        joined = if leaf_trimmed.is_empty() {
            "file".to_string()
        } else {
            leaf_trimmed
        };
    }
    joined
}

fn deduplicate_entry_path(candidate: String, used: &mut HashSet<String>) -> String {
    if used.insert(candidate.clone()) {
        return candidate;
    }
    let (prefix, file_part) = match candidate.rsplit_once('/') {
        Some((p, f)) => (Some(p), f),
        None => (None, candidate.as_str()),
    };
    let (stem, ext) = match file_part.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{}", e)),
        _ => (file_part, String::new()),
    };
    for idx in 2..=9999 {
        let next_name = format!("{} ({}){}", stem, idx, ext);
        let full = match prefix {
            Some(p) => format!("{}/{}", p, next_name),
            None => next_name,
        };
        if used.insert(full.clone()) {
            return full;
        }
    }
    candidate
}

pub async fn open_download_stream(
    coord: &SyncCoordinator,
    q: &FmDownloadQuery,
    range_header: Option<&str>,
) -> Result<FmDownloadStream> {
    if q.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_id_owned = q.item_id.clone();
        let (p, name, size) = run_blocking_fs(
            coord,
            BlockingFsTier::Interactive,
            "本地文件下载校验",
            move || -> Result<(PathBuf, String, u64)> {
                let p = resolve_allowed_existing_path_with_roots(
                    &coord_c,
                    item_id_owned.trim(),
                    &allowed_roots,
                )?;
                if !p.is_file() {
                    bail!("目标不存在或不是普通文件（目录请使用打包下载）");
                }
                let size = p.metadata().map(|m| m.len()).unwrap_or(0);
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "download.bin".to_string());
                Ok((p, name, size))
            },
        )
        .await?;

        let mut file = tokio::fs::File::open(&p).await?;
        let byte_range_hdr = range_header
            .map(str::trim)
            .filter(|s| s.starts_with("bytes=") && !s.contains(','));
        if let Some(raw_range) = byte_range_hdr {
            if let Some((start, end)) = parse_single_byte_range(raw_range, size) {
                file.seek(SeekFrom::Start(start)).await?;
                let len = end.saturating_sub(start).saturating_add(1);
                let stream =
                    futures::stream::try_unfold((file, len), |(mut reader, rem)| async move {
                        if rem == 0 {
                            return Ok::<_, std::io::Error>(None);
                        }
                        let want = (rem as usize).min(DOWNLOAD_CHUNK_BYTES);
                        let mut buf = vec![0u8; want];
                        let n = reader.read(&mut buf).await?;
                        if n == 0 {
                            Ok(None)
                        } else {
                            buf.truncate(n);
                            Ok(Some((
                                Bytes::from(buf),
                                (reader, rem.saturating_sub(n as u64)),
                            )))
                        }
                    });
                let ctype = mime_guess::from_path(&p)
                    .first_or_octet_stream()
                    .essence_str()
                    .to_string();
                return Ok(FmDownloadStream {
                    body: Body::from_stream(stream),
                    filename: name,
                    content_type: ctype,
                    content_length: Some(len),
                    status: StatusCode::PARTIAL_CONTENT,
                    content_range: Some(format!("bytes {}-{}/{}", start, end, size)),
                    accept_ranges: true,
                });
            }
            let ctype = mime_guess::from_path(&p)
                .first_or_octet_stream()
                .essence_str()
                .to_string();
            return Ok(FmDownloadStream {
                body: Body::empty(),
                filename: name,
                content_type: ctype,
                content_length: Some(0),
                status: StatusCode::RANGE_NOT_SATISFIABLE,
                content_range: Some(format!("bytes */{}", size)),
                accept_ranges: true,
            });
        }
        let (status, content_range, stream_len) = (StatusCode::OK, None, size);
        let stream =
            futures::stream::try_unfold((file, stream_len), |(mut reader, rem)| async move {
                if rem == 0 {
                    return Ok::<_, std::io::Error>(None);
                }
                let want = (rem as usize).min(DOWNLOAD_CHUNK_BYTES);
                let mut buf = vec![0u8; want];
                let n = reader.read(&mut buf).await?;
                if n == 0 {
                    Ok(None)
                } else {
                    buf.truncate(n);
                    Ok(Some((
                        Bytes::from(buf),
                        (reader, rem.saturating_sub(n as u64)),
                    )))
                }
            });
        let ctype = mime_guess::from_path(&name)
            .first_or_octet_stream()
            .essence_str()
            .to_string();
        return Ok(FmDownloadStream {
            body: Body::from_stream(stream),
            filename: name,
            content_type: ctype,
            content_length: Some(stream_len),
            status,
            content_range,
            accept_ranges: true,
        });
    }

    let drive_id_q = q.drive_id.trim().to_string();
    let item_id_q = q.item_id.clone();
    let (drive, acc, node) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let clean_id = validate_cloud_id(&item_id_q, "云端文件 ID")?;
            let node = db
                .get_node(&clean_id)?
                .ok_or_else(|| anyhow!("云端文件不存在"))?;
            ensure_cloud_node_belongs_to_drive(&node, &drive.drive_id)?;
            if node.is_dir {
                bail!("云端目标是文件夹，请使用打包下载");
            }
            Ok((drive, acc, node))
        })
        .await?;

    let passthrough_range = range_header.and_then(sanitize_passthrough_range);
    let resp = coord
        .download_cloud_file_stream_range(&drive, &acc, &node.id, passthrough_range)
        .await?;
    let upstream_status = if resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let content_range = resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let content_length = resp.content_length().or_else(|| {
        if upstream_status == StatusCode::OK && node.size > 0 {
            Some(node.size as u64)
        } else {
            None
        }
    });
    let upstream = resp.bytes_stream().map(|res| {
        res.map_err(|e| std::io::Error::other(format!("云端下载流中断: {}", e.without_url())))
    });
    let ctype = mime_guess::from_path(&node.name)
        .first_or_octet_stream()
        .essence_str()
        .to_string();
    Ok(FmDownloadStream {
        body: Body::from_stream(upstream),
        filename: node.name,
        content_type: ctype,
        content_length,
        status: upstream_status,
        content_range,
        accept_ranges: true,
    })
}

pub async fn prepare_archive_plan(
    coord: &SyncCoordinator,
    req: &FmDownloadArchiveReq,
) -> Result<PreparedArchivePlan> {
    if req.item_ids.is_empty() {
        bail!("请先选择至少一个文件或文件夹");
    }
    let format = FmArchiveFormat::parse(&req.format)?;
    let (entries, total_bytes, first_label, cloud_ctx) = if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_ids = req.item_ids.clone();
        let collected = run_blocking_fs_cancellable(
            coord,
            BlockingFsTier::Bulk,
            "扫描本地打包文件",
            move |cancel| -> Result<(Vec<ArchiveSourceEntry>, u64, String)> {
                let mut out: Vec<ArchiveSourceEntry> = Vec::new();
                let mut used: HashSet<String> = HashSet::new();
                let mut sum_bytes: u64 = 0;
                let mut first_name = String::new();

                for raw_id in &item_ids {
                    check_blocking_fs_cancelled(&cancel, "扫描本地打包文件")?;
                    let target = resolve_allowed_existing_path_with_roots(
                        &coord_c,
                        raw_id.trim(),
                        &allowed_roots,
                    )?;
                    let base_name = target
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "item".to_string());
                    if first_name.is_empty() {
                        first_name = base_name.clone();
                    }

                    if target.is_file() {
                        if out.len() >= MAX_ARCHIVE_FILES {
                            bail!("单次打包文件数超过上限（{} 个）", MAX_ARCHIVE_FILES);
                        }
                        let size = target.metadata().map(|m| m.len()).unwrap_or(0);
                        let rel =
                            deduplicate_entry_path(sanitize_entry_rel_path(&base_name), &mut used);
                        sum_bytes = sum_bytes.saturating_add(size);
                        out.push(ArchiveSourceEntry::Local {
                            archive_path: rel,
                            disk_path: target,
                            size,
                        });
                    } else if target.is_dir() {
                        let mut visited_dirs: usize = 0;
                        for entry in WalkDir::new(&target)
                            .follow_links(false)
                            .into_iter()
                            .flatten()
                        {
                            check_blocking_fs_cancelled(&cancel, "扫描本地打包文件")?;
                            let p = entry.path();
                            if is_direct_symlink(p) {
                                continue;
                            }
                            if entry.file_type().is_dir() {
                                visited_dirs += 1;
                                if visited_dirs > MAX_ARCHIVE_FOLDERS {
                                    bail!("单次打包目录数超过上限（{} 个）", MAX_ARCHIVE_FOLDERS);
                                }
                                continue;
                            }
                            if !entry.file_type().is_file() {
                                continue;
                            }
                            if out.len() >= MAX_ARCHIVE_FILES {
                                bail!("单次打包文件数超过上限（{} 个）", MAX_ARCHIVE_FILES);
                            }
                            let rel_sub = p.strip_prefix(&target).unwrap_or(p);
                            let rel_joined = Path::new(&base_name).join(rel_sub);
                            let rel_clean = rel_joined
                                .components()
                                .filter_map(|c| match c {
                                    Component::Normal(s) => Some(s.to_string_lossy().to_string()),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join("/");
                            let rel = deduplicate_entry_path(
                                sanitize_entry_rel_path(&rel_clean),
                                &mut used,
                            );
                            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                            sum_bytes = sum_bytes.saturating_add(size);
                            out.push(ArchiveSourceEntry::Local {
                                archive_path: rel,
                                disk_path: p.to_path_buf(),
                                size,
                            });
                        }
                    }
                }
                Ok((out, sum_bytes, first_name))
            },
        )
        .await?;

        (collected.0, collected.1, collected.2, None)
    } else {
        let mut used_paths: HashSet<String> = HashSet::new();
        let drive_id_q = req.drive_id.trim().to_string();
        let item_ids = req.item_ids.clone();
        let (drive, acc, cloud_entries, sum_bytes, first_name) = coord
            .db
            .run_blocking(move |db| {
                let drive = db
                    .get_drive(&drive_id_q)?
                    .ok_or_else(|| anyhow!("网盘不存在"))?;
                let acc = db
                    .get_account(&drive.account_id)?
                    .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;

                let mut out: Vec<ArchiveSourceEntry> = Vec::new();
                let mut sum_bytes: u64 = 0;
                let mut first_name = String::new();

                for raw_id in &item_ids {
                    let clean_id = validate_cloud_id(raw_id, "云端节点 ID")?;
                    let root_node = db
                        .get_node(&clean_id)?
                        .ok_or_else(|| anyhow!("云端节点 '{}' 不存在", clean_id))?;
                    ensure_cloud_node_belongs_to_drive(&root_node, &drive.drive_id)?;
                    if first_name.is_empty() {
                        first_name = root_node.name.clone();
                    }

                    if !root_node.is_dir {
                        if out.len() >= MAX_ARCHIVE_FILES {
                            bail!("单次打包文件数超过上限（{} 个）", MAX_ARCHIVE_FILES);
                        }
                        let rel = deduplicate_entry_path(
                            sanitize_entry_rel_path(&root_node.name),
                            &mut used_paths,
                        );
                        let sz = root_node.size.max(0) as u64;
                        sum_bytes = sum_bytes.saturating_add(sz);
                        out.push(ArchiveSourceEntry::Cloud {
                            archive_path: rel,
                            node_id: root_node.id,
                            size: sz,
                        });
                    } else {
                        let mut queue: VecDeque<(String, String)> = VecDeque::new();
                        let mut visited_folders: HashSet<String> = HashSet::new();
                        visited_folders.insert(root_node.id.clone());
                        queue.push_back((root_node.id.clone(), root_node.name.clone()));
                        while let Some((folder_id, rel_prefix)) = queue.pop_front() {
                            let children =
                                db.list_direct_children_alive(&drive.drive_id, &folder_id)?;
                            for child in children {
                                let child_rel = format!("{}/{}", rel_prefix, child.name);
                                if child.is_dir {
                                    if visited_folders.len() >= MAX_ARCHIVE_FOLDERS {
                                        bail!(
                                            "单次打包目录数超过上限（{} 个）",
                                            MAX_ARCHIVE_FOLDERS
                                        );
                                    }
                                    if visited_folders.insert(child.id.clone()) {
                                        queue.push_back((child.id, child_rel));
                                    }
                                } else {
                                    if out.len() >= MAX_ARCHIVE_FILES {
                                        bail!("单次打包文件数超过上限（{} 个）", MAX_ARCHIVE_FILES);
                                    }
                                    let rel = deduplicate_entry_path(
                                        sanitize_entry_rel_path(&child_rel),
                                        &mut used_paths,
                                    );
                                    let sz = child.size.max(0) as u64;
                                    sum_bytes = sum_bytes.saturating_add(sz);
                                    out.push(ArchiveSourceEntry::Cloud {
                                        archive_path: rel,
                                        node_id: child.id,
                                        size: sz,
                                    });
                                }
                            }
                        }
                    }
                }
                Ok((drive, acc, out, sum_bytes, first_name))
            })
            .await?;

        (cloud_entries, sum_bytes, first_name, Some((drive, acc)))
    };

    if entries.is_empty() {
        bail!("所选项目中没有可下载的文件（空目录无法打包）");
    }
    let use_zip64 = matches!(format, FmArchiveFormat::Zip | FmArchiveFormat::ZipStore)
        && should_use_zip64(&entries);
    let created_mtime = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let base_name = req
        .archive_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(sanitize_archive_base_name)
        .unwrap_or_else(|| {
            if req.item_ids.len() == 1 {
                sanitize_archive_base_name(&first_label)
            } else {
                format!(
                    "{}_等{}项",
                    sanitize_archive_base_name(&first_label),
                    req.item_ids.len()
                )
            }
        });
    let filename = format!("{}.{}", base_name, format.ext());

    Ok(PreparedArchivePlan {
        filename,
        format,
        file_count: entries.len(),
        total_bytes,
        use_zip64,
        created_mtime,
        cloud_ctx,
        entries,
    })
}

/// Pure in-memory byte sink used by ZIP/TAR/GZIP encoders before async chunked draining.
struct BufferedOut {
    buf: Vec<u8>,
    written: u64,
}

impl BufferedOut {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(DOWNLOAD_CHUNK_BYTES * 2),
            written: 0,
        }
    }
}

impl Write for BufferedOut {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.written = self.written.saturating_add(data.len() as u64);
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

async fn drain_out_buf(
    buf: &mut Vec<u8>,
    tx: &mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    flush_all: bool,
) -> std::io::Result<()> {
    while buf.len() >= DOWNLOAD_CHUNK_BYTES {
        let rest = buf.split_off(DOWNLOAD_CHUNK_BYTES);
        let chunk = std::mem::replace(buf, rest);
        tx.send(Ok(Bytes::from(chunk)))
            .await
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "下载连接已关闭"))?;
    }
    if flush_all && !buf.is_empty() {
        let chunk = std::mem::take(buf);
        tx.send(Ok(Bytes::from(chunk)))
            .await
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "下载连接已关闭"))?;
    }
    Ok(())
}

struct ZipCentralEntry {
    name: Vec<u8>,
    method: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_header_offset: u64,
}

fn write_zip_local_header<W: Write>(
    w: &mut W,
    name: &[u8],
    method: u16,
    use_zip64: bool,
) -> std::io::Result<()> {
    let flags: u16 = (1 << 3) | (1 << 11);
    let version_needed: u16 = if use_zip64 { 45 } else { 20 };
    let extra_len: u16 = if use_zip64 { 20 } else { 0 };
    w.write_all(&0x0403_4b50u32.to_le_bytes())?;
    w.write_all(&version_needed.to_le_bytes())?;
    w.write_all(&flags.to_le_bytes())?;
    w.write_all(&method.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0x5421u16.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    let name_len = u16::try_from(name.len()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ZIP entry path exceeds 65535 bytes",
        )
    })?;
    w.write_all(&name_len.to_le_bytes())?;
    w.write_all(&extra_len.to_le_bytes())?;
    w.write_all(name)?;
    if use_zip64 {
        w.write_all(&0x0001u16.to_le_bytes())?;
        w.write_all(&16u16.to_le_bytes())?;
        w.write_all(&0u64.to_le_bytes())?;
        w.write_all(&0u64.to_le_bytes())?;
    }
    Ok(())
}

fn write_zip_data_descriptor<W: Write>(
    w: &mut W,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    use_zip64: bool,
) -> std::io::Result<()> {
    w.write_all(&0x0807_4b50u32.to_le_bytes())?;
    w.write_all(&crc32.to_le_bytes())?;
    if use_zip64 {
        w.write_all(&comp_size.to_le_bytes())?;
        w.write_all(&uncomp_size.to_le_bytes())?;
    } else {
        let comp_u32 = u32::try_from(comp_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 compressed entry exceeded 4 GiB",
            )
        })?;
        let uncomp_u32 = u32::try_from(uncomp_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 uncompressed entry exceeded 4 GiB",
            )
        })?;
        w.write_all(&comp_u32.to_le_bytes())?;
        w.write_all(&uncomp_u32.to_le_bytes())?;
    }
    Ok(())
}

fn write_zip_central_directory<W: Write>(
    w: &mut W,
    entries: &[ZipCentralEntry],
    cd_offset: u64,
    use_zip64: bool,
) -> std::io::Result<()> {
    let mut cd_size: u64 = 0;
    let flags: u16 = (1 << 3) | (1 << 11);
    let version: u16 = if use_zip64 { 45 } else { 20 };
    for e in entries {
        let extra_len: u16 = if use_zip64 { 28 } else { 0 };
        let comp_u32 = if use_zip64 {
            u32::MAX
        } else {
            u32::try_from(e.comp_size).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "ZIP32 central directory comp_size overflow",
                )
            })?
        };
        let uncomp_u32 = if use_zip64 {
            u32::MAX
        } else {
            u32::try_from(e.uncomp_size).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "ZIP32 central directory uncomp_size overflow",
                )
            })?
        };
        let offset_u32 = if use_zip64 {
            u32::MAX
        } else {
            u32::try_from(e.local_header_offset).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "ZIP32 central directory local_header_offset overflow",
                )
            })?
        };
        let name_len = u16::try_from(e.name.len()).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP central directory entry path exceeds 65535 bytes",
            )
        })?;
        w.write_all(&0x0201_4b50u32.to_le_bytes())?;
        w.write_all(&version.to_le_bytes())?;
        w.write_all(&version.to_le_bytes())?;
        w.write_all(&flags.to_le_bytes())?;
        w.write_all(&e.method.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0x5421u16.to_le_bytes())?;
        w.write_all(&e.crc32.to_le_bytes())?;
        w.write_all(&comp_u32.to_le_bytes())?;
        w.write_all(&uncomp_u32.to_le_bytes())?;
        w.write_all(&name_len.to_le_bytes())?;
        w.write_all(&extra_len.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&offset_u32.to_le_bytes())?;
        w.write_all(&e.name)?;
        if use_zip64 {
            w.write_all(&0x0001u16.to_le_bytes())?;
            w.write_all(&24u16.to_le_bytes())?;
            w.write_all(&e.uncomp_size.to_le_bytes())?;
            w.write_all(&e.comp_size.to_le_bytes())?;
            w.write_all(&e.local_header_offset.to_le_bytes())?;
        }
        cd_size = cd_size.saturating_add(46 + e.name.len() as u64 + extra_len as u64);
    }

    if use_zip64 {
        let zip64_eocd_offset = cd_offset.saturating_add(cd_size);
        let entry_count_u64 = entries.len() as u64;
        w.write_all(&0x0606_4b50u32.to_le_bytes())?;
        w.write_all(&44u64.to_le_bytes())?;
        w.write_all(&45u16.to_le_bytes())?;
        w.write_all(&45u16.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&entry_count_u64.to_le_bytes())?;
        w.write_all(&entry_count_u64.to_le_bytes())?;
        w.write_all(&cd_size.to_le_bytes())?;
        w.write_all(&cd_offset.to_le_bytes())?;

        w.write_all(&0x0706_4b50u32.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&zip64_eocd_offset.to_le_bytes())?;
        w.write_all(&1u32.to_le_bytes())?;

        let count_u16 = entries.len().min(u16::MAX as usize) as u16;
        w.write_all(&0x0605_4b50u32.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&count_u16.to_le_bytes())?;
        w.write_all(&count_u16.to_le_bytes())?;
        w.write_all(&u32::MAX.to_le_bytes())?;
        w.write_all(&u32::MAX.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
    } else {
        let count_u16 = u16::try_from(entries.len()).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 entry count overflow",
            )
        })?;
        let cd_size_u32 = u32::try_from(cd_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 central directory size overflow",
            )
        })?;
        let cd_offset_u32 = u32::try_from(cd_offset).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 central directory offset overflow",
            )
        })?;
        w.write_all(&0x0605_4b50u32.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&count_u16.to_le_bytes())?;
        w.write_all(&count_u16.to_le_bytes())?;
        w.write_all(&cd_size_u32.to_le_bytes())?;
        w.write_all(&cd_offset_u32.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
    }
    Ok(())
}

fn write_tar_octal(buf: &mut [u8], value: u64) {
    let width = buf.len().saturating_sub(1);
    let formatted = format!("{:0width$o}", value, width = width);
    let bytes = formatted.as_bytes();
    let start = bytes.len().saturating_sub(width);
    buf[..width].copy_from_slice(&bytes[start..]);
    buf[width] = 0;
}

/// Writes a 12-byte TAR size field using octal for <8 GiB and GNU base-256 for >=8 GiB files.
fn write_tar_size(buf: &mut [u8], size: u64) {
    if size <= 0o77_777_777_777 {
        write_tar_octal(buf, size);
    } else {
        buf.fill(0);
        buf[0] = 0x80;
        let be = size.to_be_bytes();
        let start = buf.len().saturating_sub(be.len());
        buf[start..].copy_from_slice(&be);
    }
}

fn build_tar_header_block(name_bytes: &[u8], size: u64, typeflag: u8, mtime: u64) -> [u8; 512] {
    let mut hdr = [0u8; 512];
    let copy_len = name_bytes.len().min(100);
    hdr[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
    write_tar_octal(&mut hdr[100..108], 0o644);
    write_tar_octal(&mut hdr[108..116], 0);
    write_tar_octal(&mut hdr[116..124], 0);
    write_tar_size(&mut hdr[124..136], size);
    write_tar_octal(&mut hdr[136..148], mtime);
    hdr[148..156].fill(b' ');
    hdr[156] = typeflag;
    hdr[257..263].copy_from_slice(b"ustar\0");
    hdr[263..265].copy_from_slice(b"00");
    let checksum: u32 = hdr.iter().map(|&b| b as u32).sum();
    let chk_str = format!("{:06o}\0 ", checksum);
    hdr[148..156].copy_from_slice(chk_str.as_bytes());
    hdr
}

fn build_tar_entry_header_bytes(path: &str, size: u64, mtime: u64) -> Vec<u8> {
    let path_bytes = path.as_bytes();
    let mut out = Vec::with_capacity(if path_bytes.len() > 100 { 1536 } else { 512 });
    if path_bytes.len() > 100 {
        let mut long_name = path_bytes.to_vec();
        long_name.push(0);
        let long_hdr =
            build_tar_header_block(b"././@LongLink", long_name.len() as u64, b'L', mtime);
        out.extend_from_slice(&long_hdr);
        out.extend_from_slice(&long_name);
        let pad = (512 - (long_name.len() % 512)) % 512;
        if pad > 0 {
            out.resize(out.len() + pad, 0);
        }
    }
    let hdr = build_tar_header_block(path_bytes, size, b'0', mtime);
    out.extend_from_slice(&hdr);
    out
}

fn write_tar_entry_header<W: Write>(
    w: &mut W,
    path: &str,
    size: u64,
    mtime: u64,
) -> std::io::Result<()> {
    let bytes = build_tar_entry_header_bytes(path, size, mtime);
    w.write_all(&bytes)
}

fn write_tar_padding<W: Write>(w: &mut W, size: u64) -> std::io::Result<()> {
    let rem = (size % 512) as usize;
    if rem > 0 {
        w.write_all(&vec![0u8; 512 - rem])?;
    }
    Ok(())
}

enum ZipPayloadSink<'a> {
    Deflate(&'a mut DeflateEncoder<BufferedOut>),
    Store(&'a mut BufferedOut),
}

impl ZipPayloadSink<'_> {
    fn write_chunk(&mut self, data: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Deflate(enc) => enc.write_all(data),
            Self::Store(out) => out.write_all(data),
        }
    }

    fn out_buf_mut(&mut self) -> &mut Vec<u8> {
        match self {
            Self::Deflate(enc) => &mut enc.get_mut().buf,
            Self::Store(out) => &mut out.buf,
        }
    }
}

struct TarGzSink<'a>(&'a mut GzEncoder<BufferedOut>);

impl TarGzSink<'_> {
    fn write_bytes(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.0.write_all(data)
    }

    fn write_entry_header(&mut self, path: &str, size: u64, mtime: u64) -> std::io::Result<()> {
        write_tar_entry_header(self.0, path, size, mtime)
    }

    fn write_padding(&mut self, size: u64) -> std::io::Result<()> {
        write_tar_padding(self.0, size)
    }

    fn out_buf_mut(&mut self) -> &mut Vec<u8> {
        &mut self.0.get_mut().buf
    }
}

async fn stream_zip_entry(
    coord: Option<&SyncCoordinator>,
    cloud_ctx: &Option<(DriveRecord, GoogleAccount)>,
    entry: &ArchiveSourceEntry,
    exact_size: Option<u64>,
    crc: &mut Crc32Hasher,
    sink: &mut ZipPayloadSink<'_>,
    tx: &mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
) -> Result<u64> {
    let mut written: u64 = 0;
    let mut remaining = exact_size;
    let (archive_path, expected_min) = match entry {
        ArchiveSourceEntry::Local {
            archive_path,
            disk_path,
            size,
        } => {
            let mut file = tokio::fs::File::open(disk_path).await?;
            let file_len = file.metadata().await?.len();
            let expected_min = exact_size.unwrap_or_else(|| file_len.max(*size));
            let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
            loop {
                let n = file.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                let take = match remaining {
                    Some(rem) => (n as u64).min(rem) as usize,
                    None => n,
                };
                if take > 0 {
                    let slice = &buf[..take];
                    crc.update(slice);
                    sink.write_chunk(slice)?;
                    drain_out_buf(sink.out_buf_mut(), tx, false).await?;
                    written = written.saturating_add(take as u64);
                    if let Some(rem) = remaining.as_mut() {
                        *rem = rem.saturating_sub(take as u64);
                    }
                }
                if remaining == Some(0) {
                    break;
                }
            }
            (archive_path.as_str(), Some(expected_min))
        }
        ArchiveSourceEntry::Cloud {
            archive_path,
            node_id,
            size,
        } => {
            let Some(coord) = coord else {
                bail!("缺少云端调度上下文");
            };
            let Some((drive, acc)) = cloud_ctx.as_ref() else {
                bail!("缺少云端网盘上下文");
            };
            let resp = coord
                .download_cloud_file_stream(drive, acc, node_id)
                .await?;
            let expected_min = exact_size
                .or_else(|| resp.content_length())
                .or((*size > 0).then_some(*size));
            let mut stream = resp.bytes_stream();
            while let Some(item) = stream.next().await {
                let chunk = item.map_err(|e| anyhow!("云端文件流中断: {}", e.without_url()))?;
                let take = match remaining {
                    Some(rem) => (chunk.len() as u64).min(rem) as usize,
                    None => chunk.len(),
                };
                if take > 0 {
                    let slice = &chunk[..take];
                    crc.update(slice);
                    sink.write_chunk(slice)?;
                    drain_out_buf(sink.out_buf_mut(), tx, false).await?;
                    written = written.saturating_add(take as u64);
                    if let Some(rem) = remaining.as_mut() {
                        *rem = rem.saturating_sub(take as u64);
                    }
                }
                if remaining == Some(0) {
                    break;
                }
            }
            (archive_path.as_str(), expected_min)
        }
    };
    if let Some(expected) = expected_min {
        if written < expected {
            bail!(
                "归档条目 '{}' 读取提前结束（预期 {} 字节，实际 {} 字节）",
                archive_path,
                expected,
                written
            );
        }
    }
    Ok(written)
}

async fn stream_tar_entry(
    coord: Option<&SyncCoordinator>,
    cloud_ctx: &Option<(DriveRecord, GoogleAccount)>,
    entry: &ArchiveSourceEntry,
    fixed_size: bool,
    mtime: u64,
    sink: &mut TarGzSink<'_>,
    tx: &mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
) -> Result<()> {
    match entry {
        ArchiveSourceEntry::Local {
            archive_path,
            disk_path,
            size,
        } => {
            let mut file = tokio::fs::File::open(disk_path).await?;
            let file_len = file.metadata().await?.len();
            let actual_size = if fixed_size {
                *size
            } else {
                file_len.max(*size)
            };
            sink.write_entry_header(archive_path, actual_size, mtime)?;
            drain_out_buf(sink.out_buf_mut(), tx, false).await?;
            let mut remaining = actual_size;
            let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
            loop {
                let n = file.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                let take = (n as u64).min(remaining) as usize;
                if take > 0 {
                    sink.write_bytes(&buf[..take])?;
                    drain_out_buf(sink.out_buf_mut(), tx, false).await?;
                    remaining = remaining.saturating_sub(take as u64);
                }
                if remaining == 0 {
                    break;
                }
            }
            if remaining > 0 {
                bail!(
                    "归档条目 '{}' 读取提前结束（预期 {} 字节，缺少 {} 字节）",
                    archive_path,
                    actual_size,
                    remaining
                );
            }
            sink.write_padding(actual_size)?;
            drain_out_buf(sink.out_buf_mut(), tx, false).await?;
        }
        ArchiveSourceEntry::Cloud {
            archive_path,
            node_id,
            size,
        } => {
            let Some(coord) = coord else {
                bail!("缺少云端调度上下文");
            };
            let Some((drive, acc)) = cloud_ctx.as_ref() else {
                bail!("缺少云端网盘上下文");
            };
            let resp = coord
                .download_cloud_file_stream(drive, acc, node_id)
                .await?;
            let actual_size = if fixed_size {
                *size
            } else {
                resp.content_length().unwrap_or(*size)
            };
            sink.write_entry_header(archive_path, actual_size, mtime)?;
            drain_out_buf(sink.out_buf_mut(), tx, false).await?;
            let mut remaining = actual_size;
            let mut stream = resp.bytes_stream();
            while let Some(item) = stream.next().await {
                let chunk = item.map_err(|e| anyhow!("云端文件流中断: {}", e.without_url()))?;
                let take = (chunk.len() as u64).min(remaining) as usize;
                if take > 0 {
                    sink.write_bytes(&chunk[..take])?;
                    drain_out_buf(sink.out_buf_mut(), tx, false).await?;
                    remaining = remaining.saturating_sub(take as u64);
                }
                if remaining == 0 {
                    break;
                }
            }
            if remaining > 0 {
                bail!(
                    "云端归档条目 '{}' 读取提前结束（预期 {} 字节，缺少 {} 字节）",
                    archive_path,
                    actual_size,
                    remaining
                );
            }
            sink.write_padding(actual_size)?;
            drain_out_buf(sink.out_buf_mut(), tx, false).await?;
        }
    }
    Ok(())
}

enum TarVirtualSegment {
    Bytes {
        offset: u64,
        data: Vec<u8>,
    },
    Entry {
        offset: u64,
        entry: ArchiveSourceEntry,
        size: u64,
    },
}

impl TarVirtualSegment {
    fn offset(&self) -> u64 {
        match self {
            Self::Bytes { offset, .. } | Self::Entry { offset, .. } => *offset,
        }
    }

    fn len(&self) -> u64 {
        match self {
            Self::Bytes { data, .. } => data.len() as u64,
            Self::Entry { size, .. } => *size,
        }
    }
}

fn build_tar_virtual_layout(
    entries: &[ArchiveSourceEntry],
    mtime: u64,
) -> (Vec<TarVirtualSegment>, u64) {
    let mut segments = Vec::with_capacity(entries.len() * 3 + 1);
    let mut cursor: u64 = 0;
    for entry in entries {
        let (archive_path, size) = match entry {
            ArchiveSourceEntry::Local {
                archive_path, size, ..
            }
            | ArchiveSourceEntry::Cloud {
                archive_path, size, ..
            } => (archive_path.as_str(), *size),
        };
        let hdr = build_tar_entry_header_bytes(archive_path, size, mtime);
        let hdr_len = hdr.len() as u64;
        segments.push(TarVirtualSegment::Bytes {
            offset: cursor,
            data: hdr,
        });
        cursor = cursor.saturating_add(hdr_len);

        if size > 0 {
            segments.push(TarVirtualSegment::Entry {
                offset: cursor,
                entry: entry.clone(),
                size,
            });
            cursor = cursor.saturating_add(size);
        }

        let pad = (512 - (size % 512)) % 512;
        if pad > 0 {
            segments.push(TarVirtualSegment::Bytes {
                offset: cursor,
                data: vec![0u8; pad as usize],
            });
            cursor = cursor.saturating_add(pad);
        }
    }
    segments.push(TarVirtualSegment::Bytes {
        offset: cursor,
        data: vec![0u8; 1024],
    });
    cursor = cursor.saturating_add(1024);
    (segments, cursor)
}

async fn produce_tar_range_entries(
    coord: Option<&SyncCoordinator>,
    cloud_ctx: &Option<(DriveRecord, GoogleAccount)>,
    entries: &[ArchiveSourceEntry],
    mtime: u64,
    range_start: u64,
    range_end: u64,
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
) -> Result<()> {
    let (segments, _) = build_tar_virtual_layout(entries, mtime);
    let target_end_excl = range_end.saturating_add(1);

    for seg in segments {
        let seg_start = seg.offset();
        let seg_end_excl = seg_start.saturating_add(seg.len());
        if seg_end_excl <= range_start {
            continue;
        }
        if seg_start >= target_end_excl {
            break;
        }
        let slice_start = range_start.saturating_sub(seg_start);
        let slice_end_excl = target_end_excl.min(seg_end_excl).saturating_sub(seg_start);
        let want_len = slice_end_excl.saturating_sub(slice_start);
        if want_len == 0 {
            continue;
        }

        match seg {
            TarVirtualSegment::Bytes { data, .. } => {
                let mut pos = slice_start as usize;
                let end = slice_end_excl as usize;
                while pos < end {
                    let next = (pos + DOWNLOAD_CHUNK_BYTES).min(end);
                    tx.send(Ok(Bytes::copy_from_slice(&data[pos..next])))
                        .await
                        .map_err(|_| anyhow!("下载连接已关闭"))?;
                    pos = next;
                }
            }
            TarVirtualSegment::Entry { entry, .. } => match entry {
                ArchiveSourceEntry::Local {
                    archive_path,
                    disk_path,
                    ..
                } => {
                    let mut file = tokio::fs::File::open(&disk_path).await?;
                    if slice_start > 0 {
                        file.seek(SeekFrom::Start(slice_start)).await?;
                    }
                    let mut remaining = want_len;
                    let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
                    while remaining > 0 {
                        let to_read = remaining.min(buf.len() as u64) as usize;
                        let n = file.read(&mut buf[..to_read]).await?;
                        if n == 0 {
                            break;
                        }
                        tx.send(Ok(Bytes::copy_from_slice(&buf[..n])))
                            .await
                            .map_err(|_| anyhow!("下载连接已关闭"))?;
                        remaining -= n as u64;
                    }
                    if remaining > 0 {
                        bail!(
                            "归档条目 '{}' 读取提前结束（预期 {} 字节，缺少 {} 字节）",
                            archive_path,
                            want_len,
                            remaining
                        );
                    }
                }
                ArchiveSourceEntry::Cloud {
                    archive_path,
                    node_id,
                    ..
                } => {
                    let Some(coord) = coord else {
                        bail!("缺少云端调度上下文");
                    };
                    let Some((drive, acc)) = cloud_ctx.as_ref() else {
                        bail!("缺少云端网盘上下文");
                    };
                    let cloud_range = format!("bytes={}-{}", slice_start, slice_end_excl - 1);
                    let resp = coord
                        .download_cloud_file_stream_range(drive, acc, &node_id, Some(&cloud_range))
                        .await?;
                    let mut skip = if resp.status() == StatusCode::OK {
                        slice_start
                    } else {
                        0
                    };
                    let mut remaining = want_len;
                    let mut stream = resp.bytes_stream();
                    while let Some(item) = stream.next().await {
                        let chunk =
                            item.map_err(|e| anyhow!("云端文件流中断: {}", e.without_url()))?;
                        let mut slice = chunk;
                        if skip > 0 {
                            let drop_n = (slice.len() as u64).min(skip) as usize;
                            skip -= drop_n as u64;
                            if drop_n >= slice.len() {
                                continue;
                            }
                            slice = slice.slice(drop_n..);
                        }
                        let take = (slice.len() as u64).min(remaining) as usize;
                        if take > 0 {
                            tx.send(Ok(slice.slice(0..take)))
                                .await
                                .map_err(|_| anyhow!("下载连接已关闭"))?;
                            remaining -= take as u64;
                        }
                        if remaining == 0 {
                            break;
                        }
                    }
                    if remaining > 0 {
                        bail!(
                            "云端归档条目 '{}' 读取提前结束（预期 {} 字节，缺少 {} 字节）",
                            archive_path,
                            want_len,
                            remaining
                        );
                    }
                }
            },
        }
    }
    Ok(())
}

async fn produce_archive_entries(
    coord: Option<&SyncCoordinator>,
    format: FmArchiveFormat,
    use_zip64: bool,
    mtime: u64,
    cloud_ctx: &Option<(DriveRecord, GoogleAccount)>,
    entries: &[ArchiveSourceEntry],
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
) -> Result<()> {
    match format {
        FmArchiveFormat::Zip | FmArchiveFormat::ZipStore => {
            let mut out = BufferedOut::new();
            let mut central: Vec<ZipCentralEntry> = Vec::with_capacity(entries.len());

            for entry in entries {
                let (archive_path, planned_size) = match entry {
                    ArchiveSourceEntry::Local {
                        archive_path, size, ..
                    }
                    | ArchiveSourceEntry::Cloud {
                        archive_path, size, ..
                    } => (archive_path, *size),
                };
                let use_deflate =
                    format == FmArchiveFormat::Zip && !is_precompressed_media_ext(archive_path);
                let method: u16 = if use_deflate { 8 } else { 0 };
                let exact_size = if format == FmArchiveFormat::ZipStore {
                    Some(planned_size)
                } else {
                    None
                };
                let name_bytes = archive_path.as_bytes().to_vec();
                let local_offset = out.written;
                write_zip_local_header(&mut out, &name_bytes, method, use_zip64)?;
                drain_out_buf(&mut out.buf, &tx, false).await?;
                let data_start = out.written;

                let mut crc = Crc32Hasher::new();
                let uncomp_bytes = if use_deflate {
                    let mut encoder = DeflateEncoder::new(out, Compression::fast());
                    let total = stream_zip_entry(
                        coord,
                        cloud_ctx,
                        entry,
                        None,
                        &mut crc,
                        &mut ZipPayloadSink::Deflate(&mut encoder),
                        &tx,
                    )
                    .await?;
                    out = encoder.finish()?;
                    drain_out_buf(&mut out.buf, &tx, false).await?;
                    total
                } else {
                    stream_zip_entry(
                        coord,
                        cloud_ctx,
                        entry,
                        exact_size,
                        &mut crc,
                        &mut ZipPayloadSink::Store(&mut out),
                        &tx,
                    )
                    .await?
                };
                let comp_bytes = out.written.saturating_sub(data_start);
                let crc_val = crc.finalize();
                write_zip_data_descriptor(&mut out, crc_val, comp_bytes, uncomp_bytes, use_zip64)?;
                drain_out_buf(&mut out.buf, &tx, false).await?;
                central.push(ZipCentralEntry {
                    name: name_bytes,
                    method,
                    crc32: crc_val,
                    comp_size: comp_bytes,
                    uncomp_size: uncomp_bytes,
                    local_header_offset: local_offset,
                });
            }

            let cd_offset = out.written;
            write_zip_central_directory(&mut out, &central, cd_offset, use_zip64)?;
            drain_out_buf(&mut out.buf, &tx, true).await?;
        }
        FmArchiveFormat::Tar => {
            let total_size =
                compute_exact_archive_size(FmArchiveFormat::Tar, entries, false).unwrap_or(0);
            if total_size > 0 {
                produce_tar_range_entries(coord, cloud_ctx, entries, mtime, 0, total_size - 1, tx)
                    .await?;
            }
        }
        FmArchiveFormat::TarGz => {
            let mut gz = GzEncoder::new(BufferedOut::new(), Compression::fast());
            for entry in entries {
                stream_tar_entry(
                    coord,
                    cloud_ctx,
                    entry,
                    false,
                    mtime,
                    &mut TarGzSink(&mut gz),
                    &tx,
                )
                .await?;
            }
            gz.write_all(&[0u8; 1024])?;
            let mut out = gz.finish()?;
            drain_out_buf(&mut out.buf, &tx, true).await?;
        }
    }
    Ok(())
}

async fn produce_archive_stream(
    coord: SyncCoordinator,
    plan: std::sync::Arc<PreparedArchivePlan>,
    range: Option<(u64, u64)>,
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
) -> Result<()> {
    if plan.format == FmArchiveFormat::Tar {
        if let Some((start, end)) = range {
            return produce_tar_range_entries(
                Some(&coord),
                &plan.cloud_ctx,
                &plan.entries,
                plan.created_mtime,
                start,
                end,
                tx,
            )
            .await;
        }
    }
    produce_archive_entries(
        Some(&coord),
        plan.format,
        plan.use_zip64,
        plan.created_mtime,
        &plan.cloud_ctx,
        &plan.entries,
        tx,
    )
    .await
}

pub fn stream_prepared_archive(
    coord: SyncCoordinator,
    plan: std::sync::Arc<PreparedArchivePlan>,
    range_header: Option<&str>,
    head_only: bool,
) -> FmDownloadStream {
    let filename = plan.filename.clone();
    let content_type = plan.format.content_type().to_string();
    let total_exact = compute_exact_archive_size(plan.format, &plan.entries, plan.use_zip64);

    if plan.format == FmArchiveFormat::Tar {
        if let Some(total_size) = total_exact {
            if let Some(raw_range) = range_header
                .map(str::trim)
                .filter(|s| s.starts_with("bytes=") && !s.contains(','))
            {
                if let Some((start, end)) = parse_single_byte_range(raw_range, total_size) {
                    let chunk_len = end - start + 1;
                    if head_only {
                        return FmDownloadStream {
                            body: Body::empty(),
                            filename,
                            content_type,
                            content_length: Some(chunk_len),
                            status: StatusCode::PARTIAL_CONTENT,
                            content_range: Some(format!("bytes {}-{}/{}", start, end, total_size)),
                            accept_ranges: true,
                        };
                    }
                    let (tx, rx) = mpsc::channel::<std::result::Result<Bytes, std::io::Error>>(8);
                    let err_tx = tx.clone();
                    tokio::spawn(async move {
                        if let Err(err) =
                            produce_archive_stream(coord, plan, Some((start, end)), tx).await
                        {
                            tracing::warn!(error = %err, "File manager TAR range stream failed");
                            let _ = err_tx
                                .send(Err(std::io::Error::other(err.to_string())))
                                .await;
                        }
                    });
                    return FmDownloadStream {
                        body: Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx)),
                        filename,
                        content_type,
                        content_length: Some(chunk_len),
                        status: StatusCode::PARTIAL_CONTENT,
                        content_range: Some(format!("bytes {}-{}/{}", start, end, total_size)),
                        accept_ranges: true,
                    };
                }
                return FmDownloadStream {
                    body: Body::empty(),
                    filename,
                    content_type,
                    content_length: Some(0),
                    status: StatusCode::RANGE_NOT_SATISFIABLE,
                    content_range: Some(format!("bytes */{}", total_size)),
                    accept_ranges: true,
                };
            }
        }
    }

    let accept_ranges = plan.format == FmArchiveFormat::Tar && total_exact.is_some();
    if head_only {
        return FmDownloadStream {
            body: Body::empty(),
            filename,
            content_type,
            content_length: total_exact,
            status: StatusCode::OK,
            content_range: None,
            accept_ranges,
        };
    }
    let (tx, rx) = mpsc::channel::<std::result::Result<Bytes, std::io::Error>>(8);
    let err_tx = tx.clone();

    tokio::spawn(async move {
        if let Err(err) = produce_archive_stream(coord, plan, None, tx).await {
            tracing::warn!(error = %err, "File manager archive stream failed");
            let _ = err_tx
                .send(Err(std::io::Error::other(err.to_string())))
                .await;
        }
    });

    let body_stream = tokio_stream::wrappers::ReceiverStream::new(rx);
    FmDownloadStream {
        body: Body::from_stream(body_stream),
        filename,
        content_type,
        content_length: total_exact,
        status: StatusCode::OK,
        content_range: None,
        accept_ranges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    #[test]
    fn test_archive_format_parsing_and_extensions() {
        assert_eq!(FmArchiveFormat::parse("zip").unwrap().ext(), "zip");
        assert_eq!(FmArchiveFormat::parse("zip_store").unwrap().ext(), "zip");
        assert_eq!(FmArchiveFormat::parse("tar.gz").unwrap().ext(), "tar.gz");
        assert_eq!(FmArchiveFormat::parse("tar_gz").unwrap().ext(), "tar.gz");
        assert_eq!(FmArchiveFormat::parse("tar").unwrap().ext(), "tar");
        assert!(FmArchiveFormat::parse("rar").is_err());
    }

    #[test]
    fn test_zip_and_tar_gz_builders_produce_valid_headers() {
        let mut zip_buf: Vec<u8> = Vec::new();
        let name = b"folder/hello.txt";
        write_zip_local_header(&mut zip_buf, name, 0, false).unwrap();
        let payload = b"hello strmflow";
        let mut crc = Crc32Hasher::new();
        crc.update(payload);
        let crc_val = crc.finalize();
        zip_buf.extend_from_slice(payload);
        write_zip_data_descriptor(
            &mut zip_buf,
            crc_val,
            payload.len() as u64,
            payload.len() as u64,
            false,
        )
        .unwrap();
        let cd_off = zip_buf.len() as u64;
        write_zip_central_directory(
            &mut zip_buf,
            &[ZipCentralEntry {
                name: name.to_vec(),
                method: 0,
                crc32: crc_val,
                comp_size: payload.len() as u64,
                uncomp_size: payload.len() as u64,
                local_header_offset: 0,
            }],
            cd_off,
            false,
        )
        .unwrap();
        assert_eq!(&zip_buf[0..4], &0x0403_4b50u32.to_le_bytes());
        assert!(zip_buf
            .windows(4)
            .any(|w| w == 0x0605_4b50u32.to_le_bytes()));

        let mut gz_buf: Vec<u8> = Vec::new();
        {
            let mut gz = GzEncoder::new(&mut gz_buf, Compression::fast());
            write_tar_entry_header(
                &mut gz,
                "中文目录/测试文件.strm",
                payload.len() as u64,
                1_700_000_000,
            )
            .unwrap();
            gz.write_all(payload).unwrap();
            write_tar_padding(&mut gz, payload.len() as u64).unwrap();
            gz.write_all(&[0u8; 1024]).unwrap();
            gz.finish().unwrap();
        }
        let mut dec = GzDecoder::new(&gz_buf[..]);
        let mut raw_tar = Vec::new();
        dec.read_to_end(&mut raw_tar).unwrap();
        assert_eq!(raw_tar.len() % 512, 0);
        assert!(raw_tar.windows(payload.len()).any(|w| w == payload));
    }

    #[test]
    fn test_sanitize_entry_rel_path_blocks_control_char_zip_slip_and_drive_prefix() {
        assert_eq!(
            sanitize_entry_rel_path("C:/\x00../.\x07./safe/video.mkv"),
            "safe/video.mkv"
        );
        assert_eq!(sanitize_entry_rel_path(".."), "file");

        let mut big_size = [0u8; 12];
        let ten_gib: u64 = 10 * 1024 * 1024 * 1024;
        write_tar_size(&mut big_size, ten_gib);
        assert_eq!(big_size[0], 0x80);
        assert_eq!(
            u64::from_be_bytes(big_size[4..12].try_into().unwrap()),
            ten_gib
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_produce_archive_entries_streams_all_formats_without_blocking_panic() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("sample-ep01.mkv");
        let payload: Vec<u8> = (0..(DOWNLOAD_CHUNK_BYTES * 3 + 1234))
            .map(|i| ((i * 31 + 7) % 251) as u8)
            .collect();
        std::fs::write(&file_path, &payload).unwrap();

        let entries = vec![ArchiveSourceEntry::Local {
            archive_path: "Anime/sample-ep01.mkv".to_string(),
            disk_path: file_path,
            size: payload.len() as u64,
        }];

        for format in [
            FmArchiveFormat::Zip,
            FmArchiveFormat::ZipStore,
            FmArchiveFormat::Tar,
            FmArchiveFormat::TarGz,
        ] {
            let expected_exact = compute_exact_archive_size(format, &entries, false);
            let (tx, mut rx) = mpsc::channel(4);
            let entries_clone = entries.clone();
            let producer = tokio::spawn(async move {
                produce_archive_entries(
                    None,
                    format,
                    false,
                    1_700_000_000,
                    &None,
                    &entries_clone,
                    tx,
                )
                .await
            });
            let mut out = Vec::new();
            while let Some(item) = rx.recv().await {
                out.extend_from_slice(&item.unwrap());
            }
            producer.await.unwrap().unwrap();
            assert!(
                !out.is_empty(),
                "format {:?} produced empty archive",
                format
            );
            if let Some(exact) = expected_exact {
                assert_eq!(
                    out.len() as u64,
                    exact,
                    "format {:?} streamed length must match exact Content-Length",
                    format
                );
            }
            match format {
                FmArchiveFormat::Zip | FmArchiveFormat::ZipStore => {
                    assert_eq!(&out[0..4], &0x0403_4b50u32.to_le_bytes());
                    assert!(out.windows(4).any(|w| w == 0x0605_4b50u32.to_le_bytes()));
                }
                FmArchiveFormat::Tar => {
                    assert_eq!(out.len() % 512, 0);
                    assert!(out.windows(256).any(|w| w == &payload[..256]));
                }
                FmArchiveFormat::TarGz => {
                    let mut dec = GzDecoder::new(&out[..]);
                    let mut raw_tar = Vec::new();
                    dec.read_to_end(&mut raw_tar).unwrap();
                    assert_eq!(raw_tar.len() % 512, 0);
                    assert!(raw_tar.windows(256).any(|w| w == &payload[..256]));
                }
            }
        }
    }

    #[test]
    fn test_parse_single_byte_range_and_passthrough() {
        assert_eq!(parse_single_byte_range("bytes=0-99", 500), Some((0, 99)));
        assert_eq!(parse_single_byte_range("bytes=100-", 500), Some((100, 499)));
        assert_eq!(parse_single_byte_range("bytes=-50", 500), Some((450, 499)));
        assert_eq!(parse_single_byte_range("bytes=500-600", 500), None);
        assert_eq!(parse_single_byte_range("bytes=0-10, 20-30", 500), None);
        assert_eq!(
            sanitize_passthrough_range("bytes=0-1048575"),
            Some("bytes=0-1048575")
        );
        assert_eq!(sanitize_passthrough_range("bytes=0-10,20-30"), None);
        assert!(is_precompressed_media_ext("Anime/ep01.mkv"));
        assert!(!is_precompressed_media_ext("Anime/ep01.ass"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_zip64_exact_size_and_signatures() {
        let dir = tempfile::tempdir().unwrap();
        let file1 = dir.path().join("ep01.mkv");
        let file2 = dir.path().join("ep02.ass");
        let data1: Vec<u8> = (0..70_000).map(|i| (i % 251) as u8).collect();
        let data2 = b"[Script Info]\nTitle: Frieren\n".to_vec();
        std::fs::write(&file1, &data1).unwrap();
        std::fs::write(&file2, &data2).unwrap();

        let entries = vec![
            ArchiveSourceEntry::Local {
                archive_path: "Frieren/ep01.mkv".to_string(),
                disk_path: file1,
                size: data1.len() as u64,
            },
            ArchiveSourceEntry::Local {
                archive_path: "Frieren/ep02.ass".to_string(),
                disk_path: file2,
                size: data2.len() as u64,
            },
        ];

        assert!(!should_use_zip64(&entries));
        let large_virtual = vec![ArchiveSourceEntry::Cloud {
            archive_path: "Movie/4k.mkv".to_string(),
            node_id: "id1".to_string(),
            size: 5 * 1024 * 1024 * 1024,
        }];
        assert!(should_use_zip64(&large_virtual));

        let expected = compute_exact_archive_size(FmArchiveFormat::ZipStore, &entries, true)
            .expect("zip64 store size must be exact");
        let (tx, mut rx) = mpsc::channel(8);
        let entries_clone = entries.clone();
        let producer = tokio::spawn(async move {
            produce_archive_entries(
                None,
                FmArchiveFormat::ZipStore,
                true,
                1_700_000_000,
                &None,
                &entries_clone,
                tx,
            )
            .await
        });
        let mut out = Vec::new();
        while let Some(item) = rx.recv().await {
            out.extend_from_slice(&item.unwrap());
        }
        producer.await.unwrap().unwrap();
        assert_eq!(out.len() as u64, expected);
        assert_eq!(&out[0..4], &0x0403_4b50u32.to_le_bytes());
        assert!(out.windows(4).any(|w| w == 0x0606_4b50u32.to_le_bytes()));
        assert!(out.windows(4).any(|w| w == 0x0706_4b50u32.to_le_bytes()));
        assert!(out.windows(4).any(|w| w == 0x0605_4b50u32.to_le_bytes()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_tar_range_chunks_reassemble_exact_full_archive() {
        let dir = tempfile::tempdir().unwrap();
        let file1 = dir.path().join("first.bin");
        let file2 = dir.path().join("second.bin");
        let data1: Vec<u8> = (0..1300).map(|i| ((i * 17 + 3) % 256) as u8).collect();
        let data2: Vec<u8> = (0..2500).map(|i| ((i * 29 + 11) % 256) as u8).collect();
        std::fs::write(&file1, &data1).unwrap();
        std::fs::write(&file2, &data2).unwrap();

        let long_name = format!("Anime/{}/second.bin", "长路径测试目录".repeat(8));
        let entries = vec![
            ArchiveSourceEntry::Local {
                archive_path: "Anime/first.bin".to_string(),
                disk_path: file1,
                size: data1.len() as u64,
            },
            ArchiveSourceEntry::Local {
                archive_path: long_name,
                disk_path: file2,
                size: data2.len() as u64,
            },
        ];

        let mtime = 1_700_000_123u64;
        let total = compute_exact_archive_size(FmArchiveFormat::Tar, &entries, false).unwrap();

        let (tx_full, mut rx_full) = mpsc::channel(8);
        let e_full = entries.clone();
        let p_full = tokio::spawn(async move {
            produce_tar_range_entries(None, &None, &e_full, mtime, 0, total - 1, tx_full).await
        });
        let mut full = Vec::new();
        while let Some(item) = rx_full.recv().await {
            full.extend_from_slice(&item.unwrap());
        }
        p_full.await.unwrap().unwrap();
        assert_eq!(full.len() as u64, total);

        let splits = [(0, 777), (778, 2049), (2050, 4123), (4124, total - 1)];
        let mut reassembled = Vec::new();
        for (start, end) in splits {
            let (tx, mut rx) = mpsc::channel(8);
            let e = entries.clone();
            let p = tokio::spawn(async move {
                produce_tar_range_entries(None, &None, &e, mtime, start, end, tx).await
            });
            let mut part = Vec::new();
            while let Some(item) = rx.recv().await {
                part.extend_from_slice(&item.unwrap());
            }
            p.await.unwrap().unwrap();
            assert_eq!(part.len() as u64, end - start + 1);
            assert_eq!(&part[..], &full[start as usize..=end as usize]);
            reassembled.extend_from_slice(&part);
        }
        assert_eq!(reassembled, full);
    }

    #[test]
    fn test_deduplicate_entry_path_edge_cases() {
        let mut used = HashSet::new();
        assert_eq!(
            deduplicate_entry_path("notes.txt".to_string(), &mut used),
            "notes.txt"
        );
        assert_eq!(
            deduplicate_entry_path("notes.txt".to_string(), &mut used),
            "notes (2).txt"
        );
        assert_eq!(
            deduplicate_entry_path("notes.txt".to_string(), &mut used),
            "notes (3).txt"
        );

        assert_eq!(
            deduplicate_entry_path("dir/sub/README".to_string(), &mut used),
            "dir/sub/README"
        );
        assert_eq!(
            deduplicate_entry_path("dir/sub/README".to_string(), &mut used),
            "dir/sub/README (2)"
        );

        assert_eq!(
            deduplicate_entry_path("dir/.gitignore".to_string(), &mut used),
            "dir/.gitignore"
        );
        assert_eq!(
            deduplicate_entry_path("dir/.gitignore".to_string(), &mut used),
            "dir/.gitignore (2)"
        );

        assert_eq!(
            deduplicate_entry_path("dir/archive.tar.gz".to_string(), &mut used),
            "dir/archive.tar.gz"
        );
        assert_eq!(
            deduplicate_entry_path("dir/archive.tar.gz".to_string(), &mut used),
            "dir/archive.tar (2).gz"
        );
    }

    #[test]
    fn test_sanitize_archive_base_name_edge_cases() {
        assert_eq!(
            sanitize_archive_base_name("  .. /\\:*?\"<>|\x00\x1f ..  "),
            "___________"
        );
        assert_eq!(sanitize_archive_base_name(""), "strmflow-download");
        assert_eq!(sanitize_archive_base_name("   ...  "), "strmflow-download");
        assert_eq!(
            sanitize_archive_base_name("  动漫合集:第1季  "),
            "动漫合集_第1季"
        );
        let long_name = "a".repeat(120);
        assert_eq!(sanitize_archive_base_name(&long_name).len(), 80);
        let long_unicode = "影".repeat(100);
        assert_eq!(
            sanitize_archive_base_name(&long_unicode).chars().count(),
            80
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_truncated_local_archive_entries_fail_fast_without_zero_padding() {
        let dir = tempfile::tempdir().unwrap();
        let actual_payload = vec![0x5Au8; 512 + 77];
        let planned_size = 4096u64;

        let text_file = dir.path().join("notes.txt");
        let media_file = dir.path().join("video.mkv");
        std::fs::write(&text_file, &actual_payload).unwrap();
        std::fs::write(&media_file, &actual_payload).unwrap();

        let text_entries = vec![ArchiveSourceEntry::Local {
            archive_path: "Pack/notes.txt".to_string(),
            disk_path: text_file,
            size: planned_size,
        }];
        let media_entries = vec![ArchiveSourceEntry::Local {
            archive_path: "Pack/video.mkv".to_string(),
            disk_path: media_file,
            size: planned_size,
        }];

        for (format, entries) in [
            (FmArchiveFormat::Zip, &text_entries),
            (FmArchiveFormat::Zip, &media_entries),
            (FmArchiveFormat::ZipStore, &text_entries),
            (FmArchiveFormat::Tar, &text_entries),
            (FmArchiveFormat::TarGz, &text_entries),
        ] {
            let (tx, mut rx) = mpsc::channel(8);
            let entries_clone = entries.clone();
            let producer = tokio::spawn(async move {
                produce_archive_entries(
                    None,
                    format,
                    false,
                    1_700_000_000,
                    &None,
                    &entries_clone,
                    tx,
                )
                .await
            });
            let mut emitted = Vec::new();
            while let Some(item) = rx.recv().await {
                emitted.extend_from_slice(&item.unwrap());
            }
            let res = producer.await.unwrap();
            assert!(
                res.is_err(),
                "format {:?} must fail fast when local source is shorter than planned size",
                format
            );
            match format {
                FmArchiveFormat::Zip | FmArchiveFormat::ZipStore => {
                    assert!(
                        !emitted
                            .windows(4)
                            .any(|w| w == 0x0605_4b50u32.to_le_bytes()),
                        "format {:?} must not emit ZIP EOCD after truncation",
                        format
                    );
                    assert!(
                        !emitted
                            .windows(4)
                            .any(|w| w == 0x0201_4b50u32.to_le_bytes()),
                        "format {:?} must not emit ZIP Central Directory after truncation",
                        format
                    );
                }
                FmArchiveFormat::Tar => {
                    let full_size =
                        compute_exact_archive_size(FmArchiveFormat::Tar, entries, false).unwrap();
                    assert!(
                        (emitted.len() as u64) < full_size,
                        "truncated TAR must abort before padding or trailer"
                    );
                    assert_eq!(
                        emitted.len(),
                        512 + actual_payload.len(),
                        "truncated TAR must emit only header + real bytes with zero fabricated padding"
                    );
                }
                FmArchiveFormat::TarGz => {
                    let mut dec = GzDecoder::new(&emitted[..]);
                    let mut raw_tar = Vec::new();
                    assert!(
                        dec.read_to_end(&mut raw_tar).is_err(),
                        "truncated TAR.GZ must not contain a valid Gzip trailer"
                    );
                }
            }
        }

        // Verify TAR byte-range streaming also fails fast without zero-padding
        let range_start = 512u64;
        let range_end = 512 + planned_size - 1;
        let (tx, mut rx) = mpsc::channel(8);
        let entries_clone = text_entries.clone();
        let producer = tokio::spawn(async move {
            produce_tar_range_entries(
                None,
                &None,
                &entries_clone,
                1_700_000_000,
                range_start,
                range_end,
                tx,
            )
            .await
        });
        let mut emitted = Vec::new();
        while let Some(item) = rx.recv().await {
            emitted.extend_from_slice(&item.unwrap());
        }
        assert!(
            producer.await.unwrap().is_err(),
            "produce_tar_range_entries must fail fast on truncated local entry"
        );
        assert_eq!(
            emitted, actual_payload,
            "TAR range stream must not append zero-padding bytes after EOF"
        );
    }
}
