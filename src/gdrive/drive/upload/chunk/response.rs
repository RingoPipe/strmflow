use super::super::session::{parse_resumable_range_next_offset, ResumableUploadSession};
use super::super::RESUMABLE_MAX_STALL_RETRIES;
use super::ChunkSendOutcome;
use crate::gdrive::drive::{parse_file_json, GdriveDriveClient};
use crate::gdrive::http::{read_bounded_bytes, BoundedBodyError, MAX_GDRIVE_JSON_RESPONSE_BYTES};
use crate::gdrive::RequestAbortCtx;
use crate::models::CloudNode;
use anyhow::{anyhow, bail, Result};
use std::io::SeekFrom;
use tokio::io::AsyncSeekExt;

pub(super) enum CompletedResponseParse {
    Completed(Box<CloudNode>),
    RetryableBodyError(anyhow::Error),
}

pub(super) async fn parse_completed_response(
    resp: reqwest::Response,
    drive_id: &str,
    content_range: &str,
    abort_ctx: Option<RequestAbortCtx<'_>>,
) -> Result<CompletedResponseParse> {
    let body_res = read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, abort_ctx).await;
    let body_err: anyhow::Error = match body_res {
        Ok(bytes) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(val) => {
                let node = parse_file_json(&val, drive_id)
                    .ok_or_else(|| anyhow!("解析已上传的文件节点信息失败"))?;
                return Ok(CompletedResponseParse::Completed(Box::new(node)));
            }
            Err(e) => {
                let ctx = if e.is_eof() {
                    format!(
                        "断点续传分片 ({}) 完成响应 JSON 被截断（意外到达末尾）",
                        content_range
                    )
                } else {
                    format!("断点续传分片 ({}) 完成响应 JSON 格式无效", content_range)
                };
                anyhow::Error::new(e).context(ctx)
            }
        },
        Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
            bail!(
                "断点续传分片 ({}) 失败：{}",
                content_range,
                BoundedBodyError::format_too_large(max_bytes, actual)
            );
        }
        Err(BoundedBodyError::Transport(e)) => {
            let msg = format!(
                "断点续传分片 ({}) 读取完成响应体时发生网络错误",
                content_range
            );
            anyhow::Error::new(e).context(msg)
        }
        Err(BoundedBodyError::Aborted(_)) => {
            bail!("任务已取消");
        }
    };
    Ok(CompletedResponseParse::RetryableBodyError(body_err))
}

impl GdriveDriveClient<'_> {
    pub(super) async fn handle_incomplete_response(
        &self,
        session: &mut ResumableUploadSession<'_>,
        file: &mut tokio::fs::File,
        resp: reqwest::Response,
        filled: usize,
    ) -> Result<ChunkSendOutcome> {
        let abort_ctx = session.abort_ctx();
        // Per Google Drive resumable upload protocol, a 308 without a
        // Range header indicates 0 bytes have been committed so far.
        let next_offset = resp
            .headers()
            .get(reqwest::header::RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_resumable_range_next_offset)
            .unwrap_or(0);
        if next_offset > session.total_size {
            bail!(
                "断点续传服务端返回越界偏移量 {} > {}",
                next_offset,
                session.total_size
            );
        }
        if next_offset <= session.offset {
            session.stall_count += 1;
            if session.stall_count > RESUMABLE_MAX_STALL_RETRIES {
                bail!(
                    "断点续传在偏移 {}/{} 处停滞（服务端已提交 {}）",
                    session.offset,
                    session.total_size,
                    next_offset
                );
            }
            if self
                .inner
                .sleep_retry_backoff(
                    self.transfer_backoff_duration(session.stall_count - 1),
                    abort_ctx,
                )
                .await
                .is_some()
            {
                bail!("任务已取消");
            }
        } else {
            session.stall_count = 0;
        }
        if next_offset != session.offset.saturating_add(filled as u64) {
            file.seek(SeekFrom::Start(next_offset)).await?;
        }
        session.offset = next_offset;
        Ok(ChunkSendOutcome::Progressed)
    }
}
