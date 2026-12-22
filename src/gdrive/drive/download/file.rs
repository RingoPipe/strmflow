use super::part_file::{
    compact_download_part_name, reset_part_writer, PartFileGuard, STREAM_FILE_WRITE_BUF_BYTES,
};
use super::{StreamDownloadOptions, StreamDownloadRetryPolicy};
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::RequestAbortCtx;
use crate::job_control::JobControl;
use crate::models::GoogleAccount;
use crate::path_utils::to_windows_io_path;
use anyhow::{anyhow, bail, Result};
use futures::StreamExt;
use std::path::Path;
use tokio::io::{AsyncWriteExt, BufWriter};

impl GdriveDriveClient<'_> {
    pub async fn download_file_to_path(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        self.download_file_to_path_controlled(acc, file_id, target, None)
            .await
    }

    pub async fn download_file_to_path_controlled(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
        control: Option<&JobControl>,
    ) -> Result<u64> {
        self.download_file_to_path_with_options(
            acc,
            file_id,
            target,
            StreamDownloadOptions {
                range_header: None,
                policy: StreamDownloadRetryPolicy::full(),
                control,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_to_path_with_options(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<u64> {
        let url = self.inner.drive_v3_url(&format!("/files/{}", file_id));
        self.download_file_to_path_from_url_with_options(acc, &url, file_id, target, opts)
            .await
    }

    #[cfg(test)]
    pub(in crate::gdrive) async fn download_file_to_path_from_url(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        self.download_file_to_path_from_url_with_options(
            acc,
            url,
            file_id,
            target,
            StreamDownloadOptions {
                range_header: None,
                policy: StreamDownloadRetryPolicy::full(),
                control: None,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_to_path_from_url_with_options(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        target: &Path,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<u64> {
        let abort_ctx = opts.control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let initial_resp = self
            .download_file_stream_from_url_with_range(acc, url, file_id, None, opts)
            .await?;
        let mut expected_len: Option<u64> = if initial_resp.status() == reqwest::StatusCode::OK {
            initial_resp.content_length()
        } else {
            None
        };

        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        crate::path_utils::create_dir_all_inheriting_perms_async(parent).await?;

        let part_path = parent.join(compact_download_part_name());
        let io_part_path = to_windows_io_path(&part_path).into_owned();
        let io_target = to_windows_io_path(target).into_owned();
        let mut guard = PartFileGuard::new(part_path.clone());

        let max_stream_attempts = opts.policy.max_stream_attempts.max(1);
        let write_result: Result<u64> = async {
            let file = tokio::fs::File::create(&io_part_path).await?;
            let mut writer = BufWriter::with_capacity(STREAM_FILE_WRITE_BUF_BYTES, file);
            let mut total_bytes: u64 = 0;
            let mut current_resp = initial_resp;

            for stream_attempt in 0..max_stream_attempts {
                let mut stream = current_resp.bytes_stream();
                let mut stream_err: Option<anyhow::Error> = None;

                loop {
                    let next_chunk = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                        tokio::select! {
                            biased;
                            _ = ctx.wait_aborted() => bail!("任务已取消"),
                            chunk = stream.next() => chunk,
                        }
                    } else {
                        stream.next().await
                    };
                    let Some(chunk_res) = next_chunk else {
                        break;
                    };
                    match chunk_res {
                        Ok(chunk) => {
                            writer.write_all(&chunk).await?;
                            total_bytes += chunk.len() as u64;
                        }
                        Err(e) => {
                            stream_err = Some(
                                anyhow::Error::new(e)
                                    .context(format!("流式下载文件 {} 中断", file_id)),
                            );
                            break;
                        }
                    }
                }

                if stream_err.is_none() {
                    if let Some(expected) = expected_len {
                        if total_bytes != expected {
                            stream_err = Some(anyhow!(
                                "流式下载文件 {} 不完整：已接收 {}/{} 字节（意外到达末尾）",
                                file_id,
                                total_bytes,
                                expected
                            ));
                        }
                    }
                }

                if let Some(err) = stream_err {
                    if stream_attempt + 1 >= max_stream_attempts {
                        return Err(err);
                    }
                    let _ = writer.flush().await;
                    crate::metrics::record_gdrive_retry("GET", "stream_resume");
                    if opts.policy.sleep_on_retry
                        && self
                            .inner
                            .sleep_retry_backoff(
                                self.transfer_backoff_duration(stream_attempt),
                                abort_ctx,
                            )
                            .await
                            .is_some()
                    {
                        bail!("任务已取消");
                    }

                    let range_start = (total_bytes > 0).then_some(total_bytes);
                    match self
                        .download_file_stream_from_url_with_range(
                            acc,
                            url,
                            file_id,
                            range_start,
                            opts,
                        )
                        .await
                    {
                        Ok(next_resp) => {
                            if next_resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                                reset_part_writer(&mut writer).await?;
                                total_bytes = 0;
                                expected_len = next_resp.content_length();
                            }
                            current_resp = next_resp;
                            continue;
                        }
                        Err(retry_err) => {
                            if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
                                return Err(retry_err);
                            }
                            if range_start.is_some() && retry_err.to_string().contains("(416") {
                                reset_part_writer(&mut writer).await?;
                                total_bytes = 0;
                                let fresh_resp = self
                                    .download_file_stream_from_url_with_range(
                                        acc, url, file_id, None, opts,
                                    )
                                    .await?;
                                expected_len = fresh_resp.content_length();
                                current_resp = fresh_resp;
                                continue;
                            }
                            return Err(retry_err);
                        }
                    }
                }

                writer.flush().await?;
                let std_file = writer.into_inner().into_std().await;
                crate::path_utils::sync_file_perms_from_parent(&std_file, parent);
                drop(std_file);
                tokio::fs::rename(&io_part_path, &io_target).await?;
                return Ok(total_bytes);
            }

            bail!("流式下载文件 {} 中断：超过最大重试次数", file_id)
        }
        .await;

        match write_result {
            Ok(total_bytes) => {
                guard.disarm();
                Ok(total_bytes)
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&io_part_path).await;
                guard.disarm();
                Err(e)
            }
        }
    }
}
