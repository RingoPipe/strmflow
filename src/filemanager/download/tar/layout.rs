use super::super::ArchiveSourceEntry;
use super::header::build_tar_entry_header_bytes;
use anyhow::{anyhow, Result};

#[derive(Debug, Clone)]
pub(in crate::filemanager::download) enum TarVirtualSegment {
    Bytes {
        offset: u64,
        data: Vec<u8>,
    },
    Entry {
        offset: u64,
        entry_idx: usize,
        size: u64,
    },
}

impl TarVirtualSegment {
    pub(super) fn offset(&self) -> u64 {
        match self {
            Self::Bytes { offset, .. } | Self::Entry { offset, .. } => *offset,
        }
    }

    pub(super) fn len(&self) -> u64 {
        match self {
            Self::Bytes { data, .. } => data.len() as u64,
            Self::Entry { size, .. } => *size,
        }
    }
}

#[derive(Debug, Clone)]
pub(in crate::filemanager::download) struct TarVirtualLayout {
    pub(in crate::filemanager::download) segments: Vec<TarVirtualSegment>,
    pub(in crate::filemanager::download) total_size: u64,
}

pub(in crate::filemanager::download) fn try_build_tar_virtual_layout(
    entries: &[ArchiveSourceEntry],
    mtime: u64,
) -> Result<TarVirtualLayout> {
    let mut segments = Vec::with_capacity(entries.len() * 3 + 1);
    let mut cursor: u64 = 0;
    for (entry_idx, entry) in entries.iter().enumerate() {
        let archive_path = entry.archive_path();
        let size = entry.size();
        let hdr = build_tar_entry_header_bytes(archive_path, size, mtime);
        let hdr_len = hdr.len() as u64;
        segments.push(TarVirtualSegment::Bytes {
            offset: cursor,
            data: hdr,
        });
        cursor = cursor
            .checked_add(hdr_len)
            .ok_or_else(|| anyhow!("TAR 归档总大小超出 u64 上限"))?;

        if size > 0 {
            segments.push(TarVirtualSegment::Entry {
                offset: cursor,
                entry_idx,
                size,
            });
            cursor = cursor
                .checked_add(size)
                .ok_or_else(|| anyhow!("TAR 归档总大小超出 u64 上限"))?;
        }

        let pad = (512 - (size % 512)) % 512;
        if pad > 0 {
            segments.push(TarVirtualSegment::Bytes {
                offset: cursor,
                data: vec![0u8; pad as usize],
            });
            cursor = cursor
                .checked_add(pad)
                .ok_or_else(|| anyhow!("TAR 归档总大小超出 u64 上限"))?;
        }
    }
    segments.push(TarVirtualSegment::Bytes {
        offset: cursor,
        data: vec![0u8; 1024],
    });
    cursor = cursor
        .checked_add(1024)
        .ok_or_else(|| anyhow!("TAR 归档总大小超出 u64 上限"))?;
    Ok(TarVirtualLayout {
        segments,
        total_size: cursor,
    })
}

#[cfg(test)]
pub(in crate::filemanager::download) fn build_tar_virtual_layout(
    entries: &[ArchiveSourceEntry],
    mtime: u64,
) -> TarVirtualLayout {
    try_build_tar_virtual_layout(entries, mtime).expect("test TAR layout should not overflow u64")
}
