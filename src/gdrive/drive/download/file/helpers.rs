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
        let Some(file_name) = target.file_name().filter(|n| !n.is_empty()) else {
            anyhow::bail!("下载目标路径缺少有效文件名");
        };
        if file_name == "." || file_name == ".." {
            anyhow::bail!("下载目标路径不能为目录引用");
        }
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        crate::path_utils::create_dir_all_inheriting_perms_async(parent).await?;

        let part_name = compact_download_part_name();
        let part_path = parent.join(&part_name);
        if part_path.parent() != Some(parent) {
            anyhow::bail!("临时下载文件路径越界");
        }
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
    use super::{validate_downloaded_length, PartFileTarget};
    use tokio::io::{AsyncWriteExt, BufWriter};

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

    #[tokio::test]
    async fn test_part_file_target_finalize_renames_and_finish_cleans_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let target_path = dir.path().join("nested").join("movie.nfo");
        let part_target = PartFileTarget::prepare(&target_path).await.unwrap();
        let file = tokio::fs::File::create(&part_target.io_part_path)
            .await
            .unwrap();
        let mut writer = BufWriter::new(file);
        writer.write_all(b"<movie/>").await.unwrap();
        part_target.finalize(writer).await.unwrap();
        let bytes = part_target.finish(Ok(8)).await.unwrap();
        assert_eq!(bytes, 8);
        assert_eq!(tokio::fs::read(&target_path).await.unwrap(), b"<movie/>");

        let err_target_path = dir.path().join("failed.nfo");
        let err_part = PartFileTarget::prepare(&err_target_path).await.unwrap();
        let part_path_copy = err_part.io_part_path.clone();
        tokio::fs::write(&part_path_copy, b"partial").await.unwrap();
        let err = err_part
            .finish(Err(anyhow::anyhow!("stream failed")))
            .await
            .expect_err("finish must propagate error");
        assert!(err.to_string().contains("stream failed"));
        assert!(!part_path_copy.exists());
        assert!(!err_target_path.exists());

        assert!(PartFileTarget::prepare(std::path::Path::new(""))
            .await
            .is_err());
        assert!(PartFileTarget::prepare(std::path::Path::new("/"))
            .await
            .is_err());
        assert!(PartFileTarget::prepare(std::path::Path::new("dir/.."))
            .await
            .is_err());
    }
}
