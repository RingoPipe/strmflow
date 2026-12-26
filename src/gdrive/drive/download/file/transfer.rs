use super::super::part_file::{reset_part_writer, STREAM_FILE_WRITE_BUF_BYTES};
use super::helpers::{validate_downloaded_length, DownloadRequest, PartFileTarget};
use crate::gdrive::drive::GdriveDriveClient;
use anyhow::{bail, Result};
use futures::StreamExt;
use tokio::io::{AsyncWriteExt, BufWriter};

impl GdriveDriveClient<'_> {
    pub(super) async fn execute_resumable_download(
        &self,
        req: &DownloadRequest<'_>,
        target: &PartFileTarget<'_>,
        initial_resp: reqwest::Response,
        mut expected_len: Option<u64>,
    ) -> Result<u64> {
        let max_stream_attempts = req.opts.policy.max_stream_attempts.max(1);
        let file = tokio::fs::File::create(&target.io_part_path).await?;
        let mut writer = BufWriter::with_capacity(STREAM_FILE_WRITE_BUF_BYTES, file);
        let mut total_bytes: u64 = 0;
        let mut current_resp = initial_resp;

        for stream_attempt in 0..max_stream_attempts {
            let mut stream_err =
                stream_response_to_writer(current_resp, &mut writer, &mut total_bytes, req).await?;

            if stream_err.is_none() {
                stream_err = validate_downloaded_length(req.file_id, total_bytes, expected_len);
            }

            if let Some(err) = stream_err {
                if stream_attempt + 1 >= max_stream_attempts {
                    return Err(err);
                }
                current_resp = self
                    .resume_stream_after_error(
                        req,
                        stream_attempt,
                        &mut writer,
                        &mut total_bytes,
                        &mut expected_len,
                    )
                    .await?;
                continue;
            }

            target.finalize(writer).await?;
            return Ok(total_bytes);
        }

        bail!("流式下载文件 {} 中断：超过最大重试次数", req.file_id)
    }

    async fn resume_stream_after_error(
        &self,
        req: &DownloadRequest<'_>,
        stream_attempt: u32,
        writer: &mut BufWriter<tokio::fs::File>,
        total_bytes: &mut u64,
        expected_len: &mut Option<u64>,
    ) -> Result<reqwest::Response> {
        let _ = writer.flush().await;
        crate::metrics::record_gdrive_retry("GET", "stream_resume");
        if req.opts.policy.sleep_on_retry
            && self
                .inner
                .sleep_retry_backoff(
                    self.transfer_backoff_duration(stream_attempt),
                    req.abort_ctx,
                )
                .await
                .is_some()
        {
            bail!("任务已取消");
        }

        let range_start = (*total_bytes > 0).then_some(*total_bytes);
        match self
            .download_file_stream_from_url_with_range(
                req.acc,
                req.url,
                req.file_id,
                range_start,
                req.opts,
            )
            .await
        {
            Ok(next_resp) => {
                if next_resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                    reset_part_writer(writer).await?;
                    *total_bytes = 0;
                    *expected_len = next_resp.content_length();
                }
                Ok(next_resp)
            }
            Err(retry_err) => {
                if req.abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
                    return Err(retry_err);
                }
                if range_start.is_some() && retry_err.to_string().contains("(416") {
                    reset_part_writer(writer).await?;
                    *total_bytes = 0;
                    let fresh_resp = self
                        .download_file_stream_from_url_with_range(
                            req.acc,
                            req.url,
                            req.file_id,
                            None,
                            req.opts,
                        )
                        .await?;
                    *expected_len = fresh_resp.content_length();
                    return Ok(fresh_resp);
                }
                Err(retry_err)
            }
        }
    }
}

async fn stream_response_to_writer(
    resp: reqwest::Response,
    writer: &mut BufWriter<tokio::fs::File>,
    total_bytes: &mut u64,
    req: &DownloadRequest<'_>,
) -> Result<Option<anyhow::Error>> {
    let mut stream = resp.bytes_stream();
    loop {
        let next_chunk = if let Some(ctx) = req.abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                _ = ctx.wait_aborted() => bail!("任务已取消"),
                chunk = stream.next() => chunk,
            }
        } else {
            stream.next().await
        };
        let Some(chunk_res) = next_chunk else {
            return Ok(None);
        };
        match chunk_res {
            Ok(chunk) => {
                writer.write_all(&chunk).await?;
                *total_bytes = total_bytes.saturating_add(chunk.len() as u64);
            }
            Err(e) => {
                return Ok(Some(
                    anyhow::Error::new(e).context(format!("流式下载文件 {} 中断", req.file_id)),
                ));
            }
        }
    }
}
