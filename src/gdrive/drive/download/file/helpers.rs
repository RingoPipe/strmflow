use super::super::part_file::{compact_download_part_name, PartFileGuard};
use super::super::StreamDownloadOptions;
use crate::gdrive::RequestAbortCtx;
use crate::models::GoogleAccount;
use crate::path_utils::to_windows_io_path;
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncWriteExt, BufWriter};

pub(super) struct DownloadRequest<'a> {
    pub(super) acc: &'a GoogleAccount,
    pub(super) url: &'a str,
    pub(super) file_id: &'a str,
    pub(super) opts: StreamDownloadOptions<'a>,
    pub(super) abort_ctx: Option<RequestAbortCtx<'a>>,
}

impl<'a> DownloadRequest<'a> {
    pub(super) fn new(
        acc: &'a GoogleAccount,
        url: &'a str,
        file_id: &'a str,
        opts: StreamDownloadOptions<'a>,
    ) -> Self {
        let abort_ctx = opts.control.map(|c| RequestAbortCtx::from_control(Some(c)));
        Self {
            acc,
            url,
            file_id,
            opts,
            abort_ctx,
        }
    }
}

pub(super) struct PartFileTarget<'a> {
    parent: &'a Path,
    pub(super) io_part_path: PathBuf,
    io_target: PathBuf,
    guard: PartFileGuard,
}

impl<'a> PartFileTarget<'a> {
    pub(super) async fn prepare(target: &'a Path) -> Result<Self> {
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        crate::path_utils::create_dir_all_inheriting_perms_async(parent).await?;

        let part_path = parent.join(compact_download_part_name());
        let io_part_path = to_windows_io_path(&part_path).into_owned();
        let io_target = to_windows_io_path(target).into_owned();
        let guard = PartFileGuard::new(part_path);

        Ok(Self {
            parent,
            io_part_path,
            io_target,
            guard,
        })
    }

    pub(super) async fn finalize(&self, mut writer: BufWriter<tokio::fs::File>) -> Result<()> {
        writer.flush().await?;
        let std_file = writer.into_inner().into_std().await;
        crate::path_utils::sync_file_perms_from_parent(&std_file, self.parent);
        drop(std_file);
        tokio::fs::rename(&self.io_part_path, &self.io_target).await?;
        Ok(())
    }

    pub(super) async fn finish(mut self, write_result: Result<u64>) -> Result<u64> {
        match write_result {
            Ok(total_bytes) => {
                self.guard.disarm();
                Ok(total_bytes)
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&self.io_part_path).await;
                self.guard.disarm();
                Err(e)
            }
        }
    }
}

pub(super) fn initial_expected_length(resp: &reqwest::Response) -> Option<u64> {
    if resp.status() == reqwest::StatusCode::OK {
        resp.content_length()
    } else {
        None
    }
}

pub(super) fn validate_downloaded_length(
    file_id: &str,
    total_bytes: u64,
    expected_len: Option<u64>,
) -> Option<anyhow::Error> {
    expected_len.and_then(|expected| {
        (total_bytes != expected).then(|| {
            anyhow!(
                "流式下载文件 {} 不完整：已接收 {}/{} 字节（意外到达末尾）",
                file_id,
                total_bytes,
                expected
            )
        })
    })
}

#[cfg(test)]
mod tests {
    use super::validate_downloaded_length;

    #[test]
    fn test_validate_downloaded_length_matching_missing_and_mismatch() {
        assert!(validate_downloaded_length("f1", 0, None).is_none());
        assert!(validate_downloaded_length("f1", 4096, Some(4096)).is_none());

        let short_err = validate_downloaded_length("file-abc", 1024, Some(2048)).unwrap();
        let msg = short_err.to_string();
        assert!(msg.contains("file-abc"));
        assert!(msg.contains("1024/2048"));

        let over_err = validate_downloaded_length("file-over", 2049, Some(2048)).unwrap();
        assert!(over_err.to_string().contains("2049/2048"));
    }
}
