use std::path::Path;

/// Maximum size of a single local metadata file pre-read into memory while `strm_dir_locks` is held.
/// Larger files (e.g., Blu-ray PGS `.sup` tracks) fall back to on-demand disk reads during upload.
pub const UPLOAD_PRELOAD_MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

/// Maximum cumulative bytes pre-read into memory across a single upload batch to avoid OOM spikes.
pub const UPLOAD_PRELOAD_MAX_BATCH_BYTES: usize = 32 * 1024 * 1024;

/// Tracks per-file and cumulative batch byte limits when snapshotting local upload payloads under
/// `strm_dir_locks`. Files exceeding either limit return `None` so uploads fall back to disk reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadPreloadBudget {
    max_file_bytes: usize,
    remaining_batch_bytes: usize,
}

impl UploadPreloadBudget {
    pub fn new(max_file_bytes: usize, max_batch_bytes: usize) -> Self {
        Self {
            max_file_bytes,
            remaining_batch_bytes: max_batch_bytes,
        }
    }

    pub fn default_caps() -> Self {
        Self::new(
            UPLOAD_PRELOAD_MAX_FILE_BYTES,
            UPLOAD_PRELOAD_MAX_BATCH_BYTES,
        )
    }

    pub fn remaining_bytes(&self) -> usize {
        self.remaining_batch_bytes
    }

    pub fn try_preload_file(&mut self, path: &Path) -> Option<Vec<u8>> {
        let cap = self.max_file_bytes.min(self.remaining_batch_bytes);
        if cap == 0 {
            return None;
        }
        let io_path = crate::path_utils::to_windows_io_path(path);
        let meta = std::fs::metadata(io_path.as_ref()).ok()?;
        if !meta.is_file() {
            return None;
        }
        let file_len = usize::try_from(meta.len()).ok()?;
        if file_len > cap {
            return None;
        }
        let file = std::fs::File::open(io_path.as_ref()).ok()?;
        let mut buf = Vec::with_capacity(file_len);
        let mut limited = std::io::Read::take(file, (cap as u64).saturating_add(1));
        std::io::Read::read_to_end(&mut limited, &mut buf).ok()?;
        if buf.len() > cap {
            return None;
        }
        self.remaining_batch_bytes = self.remaining_batch_bytes.saturating_sub(buf.len());
        Some(buf)
    }
}
