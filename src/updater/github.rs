use super::binary;
use super::client::format_request_error;
use super::types::{current_build_commit, current_version, UpdateCheckInfo};
use super::version::is_newer_semver;
use crate::outbound::OutboundPolicy;
use anyhow::{anyhow, bail, Context, Result};
use chrono::Utc;
use futures::StreamExt;
use serde_json::Value;

pub(super) const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";
const MAX_GITHUB_API_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

async fn read_bounded_json(
    resp: reqwest::Response,
    max_bytes: usize,
    parse_context: &'static str,
) -> Result<Value> {
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes as u64 {
            bail!("GitHub API 响应大小 {} 字节超过上限 {} 字节", cl, max_bytes);
        }
    }
    let mut buf = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format_request_error("读取 GitHub API 响应失败", e))?;
        let next_len = buf
            .len()
            .checked_add(chunk.len())
            .ok_or_else(|| anyhow!("GitHub API 响应大小计算溢出"))?;
        if next_len > max_bytes {
            bail!("GitHub API 响应大小超过上限 {} 字节", max_bytes);
        }
        buf.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&buf).context(parse_context)
}

pub(super) async fn fetch_latest_stable(
    github_api_base: &str,
    github_repo: &str,
    client: &reqwest::Client,
    policy: &OutboundPolicy,
) -> Result<UpdateCheckInfo> {
    let url = format!(
        "{}/repos/{}/releases/latest",
        github_api_base.trim_end_matches('/'),
        github_repo
    );
    let validated_url = policy
        .validate_url(&url)
        .map_err(|e| anyhow!("请求 GitHub Releases 接口失败: {}", e))?;
    let resp = client
        .get(validated_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format_request_error("请求 GitHub Releases 接口失败", e))?;
    if !resp.status().is_success() {
        bail!(
            "GitHub Releases 返回异常状态 HTTP {}",
            resp.status().as_u16()
        );
    }
    let body = read_bounded_json(
        resp,
        MAX_GITHUB_API_RESPONSE_BYTES,
        "解析 GitHub Release JSON 失败",
    )
    .await?;
    let tag = body
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if tag.is_empty() {
        bail!("GitHub Release 响应缺少 tag_name");
    }
    let published_at = body
        .get("published_at")
        .and_then(Value::as_str)
        .map(str::to_string);
    let release_url = body
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let release_notes = body
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();

    let expected_suffixes = binary::current_release_asset_spec().map(|(s, _)| s);
    let mut binary_asset_name = None;
    let mut binary_asset_url = None;
    let mut binary_match_rank: Option<usize> = None;
    let mut checksums_url = None;
    if let Some(assets) = body.get("assets").and_then(Value::as_array) {
        for a in assets {
            let name = a.get("name").and_then(Value::as_str).unwrap_or("");
            let dl = a
                .get("browser_download_url")
                .and_then(Value::as_str)
                .unwrap_or("");
            if name == "SHA256SUMS.txt" && !dl.is_empty() {
                checksums_url = Some(dl.to_string());
            }
            if let Some(suffixes) = expected_suffixes {
                if !dl.is_empty() {
                    if let Some(rank) = suffixes.iter().position(|suffix| name.ends_with(suffix)) {
                        if binary_match_rank.is_none_or(|best| rank < best) {
                            binary_match_rank = Some(rank);
                            binary_asset_name = Some(name.to_string());
                            binary_asset_url = Some(dl.to_string());
                        }
                    }
                }
            }
        }
    }

    let has_update = is_newer_semver(&tag, current_version());
    Ok(UpdateCheckInfo {
        channel: "stable".to_string(),
        latest_version: tag,
        latest_commit: None,
        has_update,
        published_at,
        release_url,
        release_notes,
        binary_asset_name,
        binary_asset_url,
        checksums_url,
        checked_at: Utc::now(),
    })
}

pub(super) async fn fetch_latest_dev(
    github_api_base: &str,
    github_repo: &str,
    client: &reqwest::Client,
    policy: &OutboundPolicy,
) -> Result<UpdateCheckInfo> {
    let url = format!(
        "{}/repos/{}/commits/dev",
        github_api_base.trim_end_matches('/'),
        github_repo
    );
    let validated_url = policy
        .validate_url(&url)
        .map_err(|e| anyhow!("请求 GitHub dev 分支提交失败: {}", e))?;
    let resp = client
        .get(validated_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format_request_error("请求 GitHub dev 分支提交失败", e))?;
    if !resp.status().is_success() {
        bail!(
            "GitHub dev 提交查询返回异常状态 HTTP {}",
            resp.status().as_u16()
        );
    }
    let body = read_bounded_json(
        resp,
        MAX_GITHUB_API_RESPONSE_BYTES,
        "解析 GitHub Commit JSON 失败",
    )
    .await?;
    let full_sha = body.get("sha").and_then(Value::as_str).unwrap_or("").trim();
    if full_sha.is_empty() {
        bail!("GitHub dev 提交响应缺少 sha");
    }
    let short_sha: String = full_sha.chars().take(7).collect();
    let message = body
        .pointer("/commit/message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let published_at = body
        .pointer("/commit/committer/date")
        .and_then(Value::as_str)
        .map(str::to_string);
    let release_url = body
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let cur_commit = current_build_commit();
    let has_update = if cur_commit.is_empty() || cur_commit == "unknown" {
        true
    } else {
        !full_sha.starts_with(cur_commit) && !cur_commit.starts_with(&short_sha)
    };

    Ok(UpdateCheckInfo {
        channel: "dev".to_string(),
        latest_version: format!("dev-{}", short_sha),
        latest_commit: Some(short_sha),
        has_update,
        published_at,
        release_url,
        release_notes: message,
        binary_asset_name: None,
        binary_asset_url: None,
        checksums_url: None,
        checked_at: Utc::now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_read_bounded_json_rejects_oversized_response() {
        use axum::body::Body;
        use axum::routing::get;
        use axum::Router;

        let app = Router::new()
            .route("/small", get(|| async { r#"{"tag_name":"v1.0.0"}"# }))
            .route(
                "/large",
                get(|| async { format!(r#"{{"body":"{}"}}"#, "a".repeat(256)) }),
            )
            .route(
                "/large-stream",
                get(|| async {
                    Body::from_stream(futures::stream::iter(vec![
                        Ok::<_, std::io::Error>(format!(r#"{{"body":"{}"#, "a".repeat(80))),
                        Ok(format!(r#"{}"}}"#, "b".repeat(80))),
                    ]))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let ok_resp = client
            .get(format!("http://{}/small", addr))
            .send()
            .await
            .unwrap();
        let parsed = read_bounded_json(ok_resp, 128, "parse")
            .await
            .expect("small JSON must succeed");
        assert_eq!(parsed["tag_name"].as_str(), Some("v1.0.0"));

        let big_resp = client
            .get(format!("http://{}/large", addr))
            .send()
            .await
            .unwrap();
        let err = read_bounded_json(big_resp, 128, "parse")
            .await
            .expect_err("oversized JSON must be rejected");
        assert!(err.to_string().contains("超过上限"));

        let streamed_resp = client
            .get(format!("http://{}/large-stream", addr))
            .send()
            .await
            .unwrap();
        assert!(
            streamed_resp.content_length().is_none(),
            "chunked JSON response must omit Content-Length to exercise streaming cap"
        );
        let err = read_bounded_json(streamed_resp, 128, "parse")
            .await
            .expect_err("oversized streamed JSON must be rejected");
        assert!(err.to_string().contains("超过上限"));
    }
}
