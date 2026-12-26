use super::ResumableUploadRequest;
use crate::gdrive::drive::{
    is_retryable_transfer_status, transfer_retry_reason, GdriveDriveClient, TRANSFER_MAX_RETRIES,
};
use crate::gdrive::http::{
    compute_rate_limit_delay, read_bounded_error_text, MAX_GDRIVE_ERROR_BODY_BYTES,
};
use crate::gdrive::{ControlledTokenOutcome, RequestAbortCtx};
use crate::job_control::JobControl;
use crate::models::GoogleAccount;
use anyhow::{anyhow, bail, Result};
use serde_json::json;

pub(super) struct ResumableUploadSession<'a> {
    pub(super) acc: &'a GoogleAccount,
    pub(super) drive_id: &'a str,
    pub(super) mime: String,
    pub(super) total_size: u64,
    pub(super) client: reqwest::Client,
    pub(super) session_uri: String,
    pub(super) token: String,
    pub(super) offset: u64,
    pub(super) stall_count: u32,
    pub(super) control: Option<&'a JobControl>,
}

impl<'a> ResumableUploadSession<'a> {
    pub(super) fn abort_ctx(&self) -> Option<RequestAbortCtx<'a>> {
        self.control.map(|c| RequestAbortCtx::from_control(Some(c)))
    }
}

pub(super) fn parse_resumable_range_next_offset(range_header: &str) -> Option<u64> {
    let trimmed = range_header.trim();
    let rest = trimmed.strip_prefix("bytes=")?;
    let (_, end_str) = rest.split_once('-')?;
    let end = end_str.trim().parse::<u64>().ok()?;
    end.checked_add(1)
}

fn is_google_api_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "googleapis.com" || lower.ends_with(".googleapis.com")
}

pub(super) fn resolve_and_validate_session_uri(
    init_url: &str,
    raw_location: &str,
) -> Result<String> {
    let base =
        url::Url::parse(init_url).map_err(|e| anyhow!("初始化断点续传基础 URL 无效: {}", e))?;
    let resolved = base
        .join(raw_location.trim())
        .map_err(|e| anyhow!("断点续传 Location 请求头 URL 无效: {}", e))?;
    match resolved.scheme() {
        "http" | "https" => {}
        scheme => bail!("断点续传 Location 协议不受支持: {}", scheme),
    }
    if base.scheme() == "https" && resolved.scheme() != "https" {
        bail!("拒绝从 HTTPS 降级至非加密断点续传会话地址");
    }
    let same_origin = resolved.host_str() == base.host_str()
        && resolved.port_or_known_default() == base.port_or_known_default();
    let trusted_google_redirect = base.scheme() == "https"
        && resolved.scheme() == "https"
        && base.host_str().is_some_and(is_google_api_host)
        && resolved.host_str().is_some_and(is_google_api_host);
    if !same_origin && !trusted_google_redirect {
        bail!("拒绝向非同源目标发送断点续传 Bearer 令牌");
    }
    Ok(resolved.to_string())
}

impl GdriveDriveClient<'_> {
    pub(super) async fn initiate_resumable_session<'a>(
        &self,
        acc: &'a GoogleAccount,
        req: &ResumableUploadRequest<'a>,
        mime: String,
        total_size: u64,
    ) -> Result<ResumableUploadSession<'a>> {
        let client = self.inner.get_transfer_client();
        let meta_json = if req.existing_file_id.is_some() {
            json!({ "name": req.file_name })
        } else {
            json!({ "name": req.file_name, "parents": [req.parent_id] })
        };
        let init_method_label = if req.existing_file_id.is_some() {
            "PATCH"
        } else {
            "POST"
        };

        let abort_ctx = req.control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let mut token = match self
            .inner
            .auth()
            .get_access_token_controlled(acc, false, abort_ctx)
            .await?
        {
            ControlledTokenOutcome::Token(tok) => tok,
            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
        };
        let mut init_refreshed_auth = false;
        let mut session_uri_opt: Option<String> = None;

        for attempt in 0..TRANSFER_MAX_RETRIES {
            if abort_ctx.and_then(|ctx| ctx.check_aborted()).is_some() {
                bail!("任务已取消");
            }
            if self
                .inner
                .acquire_rate_slot_for_controlled(acc, abort_ctx)
                .await
                .is_err()
            {
                bail!("任务已取消");
            }
            let init_req = if req.existing_file_id.is_some() {
                client.patch(req.init_url)
            } else {
                client.post(req.init_url)
            };
            let req_fut = init_req
                .bearer_auth(&token)
                .header("Content-Type", "application/json; charset=UTF-8")
                .header("X-Upload-Content-Type", &mime)
                .header("X-Upload-Content-Length", total_size.to_string())
                .json(&meta_json)
                .send();
            let send_res = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    _ = ctx.wait_aborted() => bail!("任务已取消"),
                    r = req_fut => r,
                }
            } else {
                req_fut.await
            };
            match send_res {
                Ok(init_resp) => {
                    let init_status = init_resp.status();
                    if init_status.is_success() {
                        let raw_location = init_resp
                            .headers()
                            .get(reqwest::header::LOCATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| anyhow!("初始化断点续传失败：响应缺少 Location 请求头"))?
                            .to_string();
                        let resolved =
                            resolve_and_validate_session_uri(req.init_url, &raw_location)?;
                        session_uri_opt = Some(resolved);
                        break;
                    }
                    let retry_after = self.inner.parse_retry_after_headers(init_resp.headers());
                    let txt = match read_bounded_error_text(
                        init_resp,
                        MAX_GDRIVE_ERROR_BODY_BYTES,
                        abort_ctx,
                    )
                    .await
                    {
                        Ok(t) => t,
                        Err(_) => bail!("任务已取消"),
                    };
                    if init_status == reqwest::StatusCode::UNAUTHORIZED
                        && !init_refreshed_auth
                        && attempt + 1 < TRANSFER_MAX_RETRIES
                    {
                        init_refreshed_auth = true;
                        crate::metrics::record_gdrive_retry(init_method_label, "401");
                        token = match self
                            .inner
                            .auth()
                            .get_access_token_controlled(acc, true, abort_ctx)
                            .await?
                        {
                            ControlledTokenOutcome::Token(tok) => tok,
                            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
                        };
                        continue;
                    }
                    let is_retryable = is_retryable_transfer_status(init_status, &txt);
                    if is_retryable
                        && (init_status == reqwest::StatusCode::TOO_MANY_REQUESTS
                            || init_status == reqwest::StatusCode::FORBIDDEN)
                    {
                        if let Some(ra) = retry_after {
                            self.inner.apply_retry_after_cooldown(&acc.id, ra);
                        }
                    }
                    if is_retryable && attempt + 1 < TRANSFER_MAX_RETRIES {
                        crate::metrics::record_gdrive_retry(
                            init_method_label,
                            transfer_retry_reason(init_status),
                        );
                        let local_dur = self.transfer_backoff_duration(attempt);
                        let dur = compute_rate_limit_delay(local_dur, retry_after);
                        if self
                            .inner
                            .sleep_retry_backoff(dur, abort_ctx)
                            .await
                            .is_some()
                        {
                            bail!("任务已取消");
                        }
                        continue;
                    }
                    bail!("初始化断点续传失败 ({})：{}", init_status, txt);
                }
                Err(e) => {
                    if attempt + 1 < TRANSFER_MAX_RETRIES {
                        crate::metrics::record_gdrive_retry(init_method_label, "network");
                        if self
                            .inner
                            .sleep_retry_backoff(self.transfer_backoff_duration(attempt), abort_ctx)
                            .await
                            .is_some()
                        {
                            bail!("任务已取消");
                        }
                        continue;
                    }
                    return Err(anyhow::Error::new(e).context("初始化断点续传发生网络错误"));
                }
            }
        }
        let session_uri =
            session_uri_opt.ok_or_else(|| anyhow!("初始化断点续传超过最大重试次数"))?;

        Ok(ResumableUploadSession {
            acc,
            drive_id: req.drive_id,
            mime,
            total_size,
            client,
            session_uri,
            token,
            offset: 0,
            stall_count: 0,
            control: req.control,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_resumable_range_next_offset, resolve_and_validate_session_uri};

    #[test]
    fn test_resolve_and_validate_session_uri_enforces_origin_and_https() {
        assert_eq!(
            resolve_and_validate_session_uri(
                "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable",
                "/upload/drive/v3/files?upload_id=abc"
            )
            .unwrap(),
            "https://www.googleapis.com/upload/drive/v3/files?upload_id=abc"
        );
        assert_eq!(
            resolve_and_validate_session_uri(
                "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable",
                "https://upload.googleapis.com/upload/drive/v3/files?upload_id=abc"
            )
            .unwrap(),
            "https://upload.googleapis.com/upload/drive/v3/files?upload_id=abc"
        );
        assert_eq!(
            resolve_and_validate_session_uri("http://127.0.0.1:8080/upload", "/session/1").unwrap(),
            "http://127.0.0.1:8080/session/1"
        );

        // Cross-origin redirects, scheme downgrades, and non-HTTP schemes must be rejected.
        assert!(resolve_and_validate_session_uri(
            "https://www.googleapis.com/upload/drive/v3/files",
            "https://evil.example.com/steal"
        )
        .is_err());
        assert!(resolve_and_validate_session_uri(
            "https://www.googleapis.com/upload/drive/v3/files",
            "http://www.googleapis.com/upload/drive/v3/files"
        )
        .is_err());
        assert!(resolve_and_validate_session_uri(
            "http://127.0.0.1:8080/upload",
            "http://169.254.169.254/latest/meta-data"
        )
        .is_err());
        assert!(resolve_and_validate_session_uri(
            "http://127.0.0.1:8080/upload",
            "file:///etc/passwd"
        )
        .is_err());
    }

    #[test]
    fn test_parse_resumable_range_next_offset_edge_cases() {
        assert_eq!(parse_resumable_range_next_offset("bytes=0-0"), Some(1));
        assert_eq!(
            parse_resumable_range_next_offset("  bytes=0-1048575  "),
            Some(1_048_576)
        );
        assert_eq!(parse_resumable_range_next_offset("bytes=10-20"), Some(21));
        assert_eq!(parse_resumable_range_next_offset("bytes=0- 99"), Some(100));

        // Malformed headers and u64::MAX overflow must return None cleanly.
        assert_eq!(parse_resumable_range_next_offset(""), None);
        assert_eq!(parse_resumable_range_next_offset("items=0-10"), None);
        assert_eq!(parse_resumable_range_next_offset("bytes=1024"), None);
        assert_eq!(parse_resumable_range_next_offset("bytes=0-abc"), None);
        assert_eq!(
            parse_resumable_range_next_offset(&format!("bytes=0-{}", u64::MAX)),
            None
        );
    }
}
