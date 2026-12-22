use super::super::ArchiveSourceEntry;
use super::header::build_tar_entry_header_bytes;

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

pub(in crate::filemanager::download) fn build_tar_virtual_layout(
    entries: &[ArchiveSourceEntry],
    mtime: u64,
) -> TarVirtualLayout {
    let mut segments = Vec::with_capacity(entries.len() * 3 + 1);
    let mut cursor: u64 = 0;
    for (entry_idx, entry) in entries.iter().enumerate() {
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
                entry_idx,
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
    TarVirtualLayout {
        segments,
        total_size: cursor,
    }
}
