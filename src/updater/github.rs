use super::binary;
use super::client::format_request_error;
use super::types::{current_build_commit, current_version, UpdateCheckInfo};
use super::version::is_newer_semver;
use crate::outbound::OutboundPolicy;
use anyhow::{anyhow, bail, Context, Result};
use chrono::Utc;
use serde_json::Value;

pub(super) const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";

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
    let body: Value = resp.json().await.context("解析 GitHub Release JSON 失败")?;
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
    let body: Value = resp.json().await.context("解析 GitHub Commit JSON 失败")?;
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
