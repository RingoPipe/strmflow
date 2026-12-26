use crate::path_utils::{compact_temp_token, to_windows_io_path};
use anyhow::Result;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufWriter};

pub(super) const STREAM_FILE_WRITE_BUF_BYTES: usize = 64 * 1024;

pub(super) async fn reset_part_writer(writer: &mut BufWriter<tokio::fs::File>) -> Result<()> {
    writer.flush().await?;
    writer.get_mut().set_len(0).await?;
    writer.seek(SeekFrom::Start(0)).await?;
    Ok(())
}

pub(super) fn compact_download_part_name() -> String {
    format!(".sfd_{}.part", compact_temp_token())
}

fn remove_part_file_with_retry(path: &Path) {
    let io_path = to_windows_io_path(path);
    // On Windows, if a task is aborted while `tokio::fs::File::write_all` is
    // still finishing on the blocking pool, an immediate unlink can hit
    // ERROR_SHARING_VIOLATION. Retry briefly off the Tokio worker thread until
    // the file handle is released.
    for attempt in 0..10u32 {
        match std::fs::remove_file(io_path.as_ref()) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 9 => {
                let delay_ms = (5u64 << attempt.min(5)).min(50);
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            Err(_) => return,
        }
    }
}

pub(super) struct PartFileGuard {
    path: Option<PathBuf>,
}

impl PartFileGuard {
    pub(super) fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    pub(super) fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if let Some(p) = self.path.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn_blocking(move || remove_part_file_with_retry(&p));
            } else {
                remove_part_file_with_retry(&p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compact_download_part_name_is_bounded_and_ends_with_part() {
        let name = compact_download_part_name();
        assert!(name.starts_with(".sfd_"));
        assert!(name.ends_with(".part"));
        assert_eq!(name.len(), 20, "compact .part filename must be 20 chars");
    }

    #[test]
    fn test_part_file_guard_removes_on_drop_and_preserves_when_disarmed() {
        let dir = tempfile::tempdir().unwrap();
        let removed_path = dir.path().join("cleanup.part");
        std::fs::write(&removed_path, b"partial").unwrap();
        {
            let _guard = PartFileGuard::new(removed_path.clone());
        }
        assert!(!removed_path.exists());

        let kept_path = dir.path().join("kept.part");
        std::fs::write(&kept_path, b"complete").unwrap();
        {
            let mut guard = PartFileGuard::new(kept_path.clone());
            guard.disarm();
        }
        assert!(kept_path.exists());

        // Dropping a guard whose target file is already missing must be a clean no-op.
        let missing_path = dir.path().join("already-gone.part");
        let _guard = PartFileGuard::new(missing_path);
    }

    #[tokio::test]
    async fn test_reset_part_writer_truncates_and_rewinds_to_zero() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stream.part");
        let file = tokio::fs::File::create(&path).await.unwrap();
        let mut writer = BufWriter::new(file);
        writer.write_all(b"stale-prefix-bytes").await.unwrap();

        reset_part_writer(&mut writer).await.unwrap();
        writer.write_all(b"fresh").await.unwrap();
        writer.flush().await.unwrap();

        let content = tokio::fs::read(&path).await.unwrap();
        assert_eq!(content, b"fresh");
    }
}
