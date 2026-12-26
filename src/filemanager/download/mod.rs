#![warn(clippy::too_many_lines)]

mod helpers;
mod io_pipe;
mod plan;
mod single;
mod stream;
mod tar;
mod zip;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use plan::prepare_archive_plan;
pub use single::open_download_stream;
pub use stream::stream_prepared_archive;

use self::tar::TarVirtualLayout;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::{bail, Result};
use axum::body::Body;
use axum::http::StatusCode;
use std::path::PathBuf;
use std::sync::Arc;

const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;
const ARCHIVE_CHANNEL_CAPACITY: usize = 8;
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

impl ArchiveSourceEntry {
    fn archive_path(&self) -> &str {
        match self {
            Self::Local { archive_path, .. } | Self::Cloud { archive_path, .. } => {
                archive_path.as_str()
            }
        }
    }

    fn size(&self) -> u64 {
        match self {
            Self::Local { size, .. } | Self::Cloud { size, .. } => *size,
        }
    }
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
    tar_layout: Option<Arc<TarVirtualLayout>>,
}

struct ArchiveSourceCtx<'a> {
    coord: Option<&'a SyncCoordinator>,
    cloud_ctx: &'a Option<(DriveRecord, GoogleAccount)>,
    cancel: Option<&'a JobControl>,
    byte_tracker: Option<crate::metrics::ArchiveByteTracker>,
}
