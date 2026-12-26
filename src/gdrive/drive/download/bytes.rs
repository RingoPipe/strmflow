use super::MAX_DOWNLOAD_FILE_BYTES;
use crate::gdrive::drive::{GdriveDriveClient, TransferRetryCtx, TransferSuccessOutcome};
use crate::gdrive::RequestAbortCtx;
use crate::job_control::JobControl;
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use futures::StreamExt;

impl GdriveDriveClient<'_> {
    pub async fn download_file_bytes(&self, acc: &GoogleAccount, file_id: &str) -> Result<Vec<u8>> {
        self.download_file_bytes_controlled(acc, file_id, None)
            .await
    }

    pub async fn download_file_bytes_controlled(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        control: Option<&JobControl>,
    ) -> Result<Vec<u8>> {
        self.download_file_bytes_with_limit_controlled(
            acc,
            file_id,
            MAX_DOWNLOAD_FILE_BYTES,
            control,
        )
        .await
    }

    #[cfg(test)]
    pub(in crate::gdrive) async fn download_file_bytes_with_limit(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        max_bytes: usize,
    ) -> Result<Vec<u8>> {
        self.download_file_bytes_with_limit_controlled(acc, file_id, max_bytes, None)
            .await
    }

    pub(in crate::gdrive) async fn download_file_bytes_with_limit_controlled(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        max_bytes: usize,
        control: Option<&JobControl>,
    ) -> Result<Vec<u8>> {
        let safe_file_id = crate::gdrive::drive::validate_and_encode_drive_id(file_id, "file_id")?;
        let abort_ctx = control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let client = self.inner.get_client();
        let file_url = self.inner.drive_v3_url(&format!("/files/{}", safe_file_id));
        let network_prefix = format!("下载文件 {}", file_id);
        let ctx = TransferRetryCtx {
            method_label: "GET",
            operation: "download_file_bytes",
            target_label: file_id,
            http_err_prefix: "下载云端文件失败",
            network_err_prefix: &network_prefix,
            abort_ctx,
        };

        self.execute_transfer_with_retry(
            acc,
            ctx,
            |token| {
                let client = client.clone();
                let url = file_url.clone();
                async move {
                    client
                        .get(&url)
                        .bearer_auth(&token)
                        .query(&[("alt", "media"), ("supportsAllDrives", "true")])
                        .send()
                        .await
                }
            },
            |resp| async move {
                if let Some(len) = resp.content_length() {
                    if len > max_bytes as u64 {
                        crate::metrics::record_gdrive_download_size_limit_rejection(
                            "content_length",
                        );
                        tracing::warn!(
                            file_id = %file_id,
                            content_length = len,
                            max_bytes,
                            stage = "content_length",
                            "Rejected in-memory Google Drive download exceeding size ceiling"
                        );
                        bail!(
                            "文件体积 ({} 字节) 超过内存下载安全上限 ({} MiB)，请改用流式落盘下载",
                            len,
                            max_bytes / (1024 * 1024)
                        );
                    }
                }
                const MAX_INITIAL_CAPACITY: usize = 1024 * 1024;
                let init_cap = resp
                    .content_length()
                    .and_then(|n| usize::try_from(n).ok())
                    .map(|n| n.min(max_bytes).min(MAX_INITIAL_CAPACITY))
                    .unwrap_or(0);
                let mut buf = Vec::with_capacity(init_cap);
                let mut stream = resp.bytes_stream();
                loop {
                    let next_chunk = if let Some(ac) = abort_ctx.filter(|c| c.is_active()) {
                        tokio::select! {
                            biased;
                            _ = ac.wait_aborted() => bail!("任务已取消"),
                            chunk = stream.next() => chunk,
                        }
                    } else {
                        stream.next().await
                    };
                    let Some(chunk) = next_chunk else {
                        break;
                    };
                    match chunk {
                        Ok(bytes) => {
                            let received_bytes = buf.len().saturating_add(bytes.len());
                            if received_bytes > max_bytes {
                                crate::metrics::record_gdrive_download_size_limit_rejection(
                                    "stream",
                                );
                                tracing::warn!(
                                    file_id = %file_id,
                                    received_bytes,
                                    max_bytes,
                                    stage = "stream",
                                    "Aborted in-memory Google Drive download exceeding size ceiling during stream"
                                );
                                bail!(
                                    "文件下载体积超过内存安全上限 ({} MiB)，已中断以防止内存溢出",
                                    max_bytes / (1024 * 1024)
                                );
                            }
                            buf.extend_from_slice(&bytes);
                        }
                        Err(e) => {
                            return Ok(TransferSuccessOutcome::RetryNetwork(anyhow::Error::new(e)));
                        }
                    }
                }
                Ok(TransferSuccessOutcome::Done(buf))
            },
        )
        .await
    }
}
