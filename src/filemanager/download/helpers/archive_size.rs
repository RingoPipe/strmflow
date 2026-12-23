use super::super::{ArchiveSourceEntry, FmArchiveFormat, ZIP64_THRESHOLD_BYTES};
use std::path::Path;

pub(in crate::filemanager::download) fn is_precompressed_media_ext(path: &str) -> bool {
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

pub(in crate::filemanager::download) fn round_up_512(n: u64) -> u64 {
    let rem = n % 512;
    if rem == 0 {
        n
    } else {
        n.saturating_add(512 - rem)
    }
}

pub(in crate::filemanager::download) fn should_use_zip64(entries: &[ArchiveSourceEntry]) -> bool {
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

pub(in crate::filemanager::download) fn compute_exact_archive_size(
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
