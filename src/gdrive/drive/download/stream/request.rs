use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::{ControlledTokenOutcome, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};

fn validate_range_header(raw: &str) -> Result<&str> {
    let trimmed = raw.trim();
    if trimmed.bytes().any(|b| b.is_ascii_control()) {
        bail!("无效的 Range 请求头：包含控制字符");
    }
    let Some(spec_list) = trimmed.strip_prefix("bytes=") else {
        bail!("无效的 Range 请求头：仅支持 bytes= 范围");
    };
    let mut count = 0usize;
    for part in spec_list.split(',') {
        let part = part.trim();
        let Some((start_s, end_s)) = part.split_once('-') else {
            bail!("无效的 Range 请求头格式");
        };
        let start_s = start_s.trim();
        let end_s = end_s.trim();
        if start_s.is_empty() && end_s.is_empty() {
            bail!("无效的 Range 请求头：起止偏移不能同时为空");
        }
        if start_s.is_empty() {
            let suffix = end_s
                .parse::<u64>()
                .map_err(|_| anyhow::anyhow!("无效的 Range 后缀长度"))?;
            if suffix == 0 {
                bail!("无效的 Range 后缀长度：必须大于 0");
            }
        } else {
            let start = start_s
                .parse::<u64>()
                .map_err(|_| anyhow::anyhow!("无效的 Range 起始偏移"))?;
            if !end_s.is_empty() {
                let end = end_s
                    .parse::<u64>()
                    .map_err(|_| anyhow::anyhow!("无效的 Range 结束偏移"))?;
                if start > end {
                    bail!("无效的 Range 范围：起始偏移大于结束偏移");
                }
            }
        }
        count += 1;
    }
    if count == 0 {
        bail!("无效的 Range 请求头");
    }
    Ok(trimmed)
}

impl GdriveDriveClient<'_> {
    pub(super) async fn send_stream_download_request(
        &self,
        client: &reqwest::Client,
        acc: &GoogleAccount,
        url: &str,
        range_header: Option<&str>,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<std::result::Result<reqwest::Response, reqwest::Error>> {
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
        let token = match self
            .inner
            .auth()
            .get_access_token_controlled(acc, false, abort_ctx)
            .await?
        {
            ControlledTokenOutcome::Token(tok) => tok,
            ControlledTokenOutcome::Aborted(_) => bail!("任务已取消"),
        };
        let mut req = client
            .get(url)
            .bearer_auth(&token)
            .query(&[("alt", "media"), ("supportsAllDrives", "true")]);
        if let Some(r) = range_header.map(str::trim).filter(|s| !s.is_empty()) {
            let safe_range = validate_range_header(r)?;
            req = req.header(reqwest::header::RANGE, safe_range);
        }
        let req_fut = req.send();
        let send_res = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                _ = ctx.wait_aborted() => bail!("任务已取消"),
                r = req_fut => r,
            }
        } else {
            req_fut.await
        };
        Ok(send_res)
    }
}

#[cfg(test)]
mod tests {
    use super::validate_range_header;

    #[test]
    fn test_validate_range_header_accepts_valid_and_rejects_malformed_or_inverted() {
        assert_eq!(validate_range_header("bytes=0-15").unwrap(), "bytes=0-15");
        assert_eq!(validate_range_header("bytes=1024-").unwrap(), "bytes=1024-");
        assert_eq!(validate_range_header("bytes=-512").unwrap(), "bytes=-512");
        assert_eq!(
            validate_range_header("bytes=0-10, 20-30").unwrap(),
            "bytes=0-10, 20-30"
        );

        assert!(validate_range_header("items=0-10").is_err());
        assert!(validate_range_header("bytes=20-10").is_err());
        assert!(validate_range_header("bytes=-0").is_err());
        assert!(validate_range_header("bytes=-").is_err());
        assert!(validate_range_header("bytes=0-10\r\nX-Injected: 1").is_err());
        assert!(validate_range_header("bytes=abc-def").is_err());
    }
}
