use anyhow::{anyhow, bail, Context, Result};
use futures::StreamExt;
use sha2::{Digest, Sha256};
use std::path::Path;
use tokio::io::AsyncWriteExt;

pub(super) const MAX_CHECKSUMS_BYTES: usize = 64 * 1024;
pub(super) const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

pub(super) async fn wait_shutdown_signal(
    shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
) {
    match shutdown_rx.as_mut() {
        Some(rx) => {
            if *rx.borrow() {
                return;
            }
            loop {
                if rx.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
                if *rx.borrow() {
                    return;
                }
            }
        }
        None => std::future::pending::<()>().await,
    }
}

#[cfg(test)]
pub(crate) async fn download_text_with_limit(
    resp: reqwest::Response,
    max_bytes: usize,
    label: &str,
) -> Result<String> {
    download_text_with_limit_cancellable(resp, max_bytes, label, &mut None).await
}

pub(super) async fn download_text_with_limit_cancellable(
    resp: reqwest::Response,
    max_bytes: usize,
    label: &str,
    shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<String> {
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes as u64 {
            bail!("{} 大小 {} 字节超过上限 {} 字节", label, cl, max_bytes);
        }
    }
    let mut buf = Vec::new();
    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            biased;
            () = wait_shutdown_signal(shutdown_rx) => {
                bail!("服务正在关闭，已取消下载 {}", label);
            }
            chunk = stream.next() => chunk,
        };
        let Some(chunk) = next else {
            break;
        };
        let chunk = chunk.map_err(|e| {
            super::super::format_request_error(&format!("读取 {} 数据失败", label), e)
        })?;
        let next_len = buf
            .len()
            .checked_add(chunk.len())
            .ok_or_else(|| anyhow!("{} 大小计算溢出", label))?;
        if next_len > max_bytes {
            bail!("{} 大小超过上限 {} 字节", label, max_bytes);
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf).with_context(|| format!("{} 不是有效的 UTF-8 文本", label))
}

#[cfg(test)]
pub(crate) async fn download_file_with_sha256(
    resp: reqwest::Response,
    dest_path: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<String> {
    download_file_with_sha256_cancellable(resp, dest_path, max_bytes, label, &mut None).await
}

pub(super) async fn download_file_with_sha256_cancellable(
    resp: reqwest::Response,
    dest_path: &Path,
    max_bytes: u64,
    label: &str,
    shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<String> {
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes {
            bail!("{} 大小 {} 字节超过上限 {} 字节", label, cl, max_bytes);
        }
    }
    let mut file = tokio::fs::File::create(dest_path)
        .await
        .with_context(|| format!("创建临时下载文件失败: {}", dest_path.display()))?;
    let download_res: Result<String> = async {
        let mut hasher = Sha256::new();
        let mut total_bytes = 0u64;
        let mut stream = resp.bytes_stream();
        loop {
            let next = tokio::select! {
                biased;
                () = wait_shutdown_signal(shutdown_rx) => {
                    bail!("服务正在关闭，已取消下载 {}", label);
                }
                chunk = stream.next() => chunk,
            };
            let Some(chunk) = next else {
                break;
            };
            let chunk = chunk.map_err(|e| {
                super::super::format_request_error(&format!("读取 {} 数据失败", label), e)
            })?;
            let next_total = total_bytes
                .checked_add(chunk.len() as u64)
                .ok_or_else(|| anyhow!("{} 大小计算溢出", label))?;
            if next_total > max_bytes {
                bail!("{} 大小超过上限 {} 字节", label, max_bytes);
            }
            hasher.update(&chunk);
            file.write_all(&chunk)
                .await
                .with_context(|| format!("写入临时下载文件失败: {}", dest_path.display()))?;
            total_bytes = next_total;
        }
        file.flush()
            .await
            .with_context(|| format!("刷新临时下载文件失败: {}", dest_path.display()))?;
        file.sync_all()
            .await
            .with_context(|| format!("同步临时下载文件失败: {}", dest_path.display()))?;
        Ok(format!("{:x}", hasher.finalize()))
    }
    .await;
    drop(file);
    if download_res.is_err() {
        let _ = tokio::fs::remove_file(dest_path).await;
    }
    download_res
}
