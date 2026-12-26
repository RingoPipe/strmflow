use super::http::{read_http_response_streaming, PullNdjsonScanner};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::fmt::Write as _;
use std::time::Duration;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

pub(crate) const MAX_PULL_ERROR_BODY_BYTES: usize = 64 * 1024;
const MAX_PULL_NDJSON_LINE_BYTES: usize = 256 * 1024;
pub(crate) const MAX_DOCKER_CONTROL_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

async fn send_docker_http_request(
    socket_path: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<BufReader<UnixStream>> {
    let mut stream = UnixStream::connect(socket_path)
        .await
        .with_context(|| format!("无法连接 Docker Socket: {}", socket_path))?;
    let payload_bytes = match body {
        Some(v) => serde_json::to_vec(v)?,
        None => Vec::new(),
    };
    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n",
        method, path
    );
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        let _ = write!(req, "Content-Length: {}\r\n", payload_bytes.len());
    } else if method.eq_ignore_ascii_case("POST") {
        req.push_str("Content-Length: 0\r\n");
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await?;
    if !payload_bytes.is_empty() {
        stream.write_all(&payload_bytes).await?;
    }
    stream.flush().await?;
    Ok(BufReader::new(stream))
}

async fn docker_request_stream<F>(
    socket_path: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
    timeout: Duration,
    on_chunk: F,
) -> Result<u16>
where
    F: FnMut(u16, &[u8]) -> Result<()>,
{
    tokio::time::timeout(timeout, async {
        let mut reader = send_docker_http_request(socket_path, method, path, body).await?;
        read_http_response_streaming(&mut reader, method, on_chunk).await
    })
    .await
    .map_err(|_| anyhow!("Docker Engine 请求超时 ({} {})", method, path))?
}

pub async fn docker_request(
    socket_path: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<(u16, Vec<u8>)> {
    docker_request_with_limit(
        socket_path,
        method,
        path,
        body,
        timeout,
        MAX_DOCKER_CONTROL_RESPONSE_BYTES,
    )
    .await
}

pub(crate) async fn docker_request_with_limit(
    socket_path: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
    timeout: Duration,
    max_response_bytes: usize,
) -> Result<(u16, Vec<u8>)> {
    let mut resp_body = Vec::new();
    let status = docker_request_stream(
        socket_path,
        method,
        path,
        body,
        timeout,
        |_status, chunk| {
            let next_len = resp_body
                .len()
                .checked_add(chunk.len())
                .ok_or_else(|| anyhow!("Docker Engine 响应大小溢出 ({} {})", method, path))?;
            if next_len > max_response_bytes {
                bail!(
                    "Docker Engine 响应超过最大缓冲限制 {} 字节 ({} {})",
                    max_response_bytes,
                    method,
                    path
                );
            }
            resp_body.extend_from_slice(chunk);
            Ok(())
        },
    )
    .await?;
    Ok((status, resp_body))
}

pub async fn pull_image(socket_path: &str, image_ref: &str) -> Result<String> {
    let (repo, tag) = crate::updater::split_image_repo_and_tag(image_ref);
    let encoded_repo =
        percent_encoding::utf8_percent_encode(&repo, percent_encoding::NON_ALPHANUMERIC);
    let encoded_tag =
        percent_encoding::utf8_percent_encode(&tag, percent_encoding::NON_ALPHANUMERIC);
    let pull_path = format!(
        "/images/create?fromImage={}&tag={}",
        encoded_repo, encoded_tag
    );

    let mut scanner = PullNdjsonScanner::new(MAX_PULL_NDJSON_LINE_BYTES);
    let mut error_body = Vec::new();
    let status = docker_request_stream(
        socket_path,
        "POST",
        &pull_path,
        None,
        Duration::from_secs(300),
        |status, chunk| {
            if (200..300).contains(&status) {
                scanner.push(chunk, image_ref)
            } else {
                let remaining = MAX_PULL_ERROR_BODY_BYTES.saturating_sub(error_body.len());
                if remaining > 0 {
                    let take = chunk.len().min(remaining);
                    error_body.extend_from_slice(&chunk[..take]);
                }
                Ok(())
            }
        },
    )
    .await?;
    if !(200..300).contains(&status) {
        let msg = String::from_utf8_lossy(&error_body);
        bail!(
            "拉取镜像 {} 失败 (HTTP {}): {}",
            image_ref,
            status,
            msg.trim()
        );
    }
    scanner.finish(image_ref)?;

    let encoded_ref =
        percent_encoding::utf8_percent_encode(image_ref, percent_encoding::NON_ALPHANUMERIC);
    let (img_st, img_body) = docker_request(
        socket_path,
        "GET",
        &format!("/images/{}/json", encoded_ref),
        None,
        Duration::from_secs(15),
    )
    .await?;
    if img_st != 200 {
        bail!("拉取后无法读取镜像 {} 元数据 (HTTP {})", image_ref, img_st);
    }
    let img_json: Value = serde_json::from_slice(&img_body)?;
    Ok(img_json
        .get("Id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string())
}
