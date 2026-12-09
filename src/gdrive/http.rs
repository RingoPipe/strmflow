use super::{AbortReason, ControlledJsonOutcome, GoogleDriveHub, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use rand::Rng;
use reqwest::StatusCode;
use serde_json::json;
use std::time::{Duration, Instant};

impl GoogleDriveHub {
    pub(super) async fn acquire_rate_slot_for(&self, acc: &GoogleAccount) {
        let _ = self.acquire_rate_slot_for_controlled(acc, None).await;
    }

    pub(super) async fn acquire_rate_slot_for_controlled(
        &self,
        acc: &GoogleAccount,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> std::result::Result<(), AbortReason> {
        if let Some(ctx) = abort_ctx {
            if let Some(reason) = ctx.check_aborted() {
                return Err(reason);
            }
        }
        let wait_dur = {
            let mut guard = self.state.lock();
            let qps = acc.qps_limit.unwrap_or(guard.qps_limit).clamp(0.2, 50.0);
            let interval = Duration::from_secs_f64(1.0 / qps);
            let now = Instant::now();
            let slot = guard.account_slots.entry(acc.id.clone()).or_insert(now);
            if *slot <= now {
                *slot = now + interval;
                Duration::ZERO
            } else {
                let wait = *slot - now;
                *slot += interval;
                wait
            }
        };
        if !wait_dur.is_zero() {
            if let Some(ctx) = abort_ctx {
                if let Some(reason) = ctx.sleep_interruptible(wait_dur).await {
                    return Err(reason);
                }
            } else {
                tokio::time::sleep(wait_dur).await;
            }
        }
        Ok(())
    }


    pub(super) async fn get_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<serde_json::Value> {
        match self
            .get_json_with_retry_controlled(acc, url, query, None)
            .await?
        {
            ControlledJsonOutcome::Value(v) => Ok(v),
            ControlledJsonOutcome::Aborted(_) => bail!("Google API request aborted for {}", url),
        }
    }

    pub(super) async fn get_json_with_retry_controlled(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledJsonOutcome> {
        let client = self.get_client();
        for attempt in 0..7u32 {
            if let Some(ctx) = abort_ctx {
                if let Some(reason) = ctx.check_aborted() {
                    return Ok(ControlledJsonOutcome::Aborted(reason));
                }
            }
            if let Err(reason) = self.acquire_rate_slot_for_controlled(acc, abort_ctx).await {
                return Ok(ControlledJsonOutcome::Aborted(reason));
            }
            let token = self.get_access_token(acc, false).await?;
            let req_fut = client.get(url).bearer_auth(&token).query(query).send();
            let res = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    reason = ctx.wait_aborted() => return Ok(ControlledJsonOutcome::Aborted(reason)),
                    r = req_fut => r,
                }
            } else {
                req_fut.await
            };

            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status == StatusCode::OK {
                        let json_val: serde_json::Value = resp.json().await?;
                        return Ok(ControlledJsonOutcome::Value(json_val));
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(200..850);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        let dur = Duration::from_millis(backoff_ms);
                        if let Some(ctx) = abort_ctx {
                            if let Some(reason) = ctx.sleep_interruptible(dur).await {
                                return Ok(ControlledJsonOutcome::Aborted(reason));
                            }
                        } else {
                            tokio::time::sleep(dur).await;
                        }
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(200..700);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        let dur = Duration::from_millis(backoff_ms);
                        if let Some(ctx) = abort_ctx {
                            if let Some(reason) = ctx.sleep_interruptible(dur).await {
                                return Ok(ControlledJsonOutcome::Aborted(reason));
                            }
                        } else {
                            tokio::time::sleep(dur).await;
                        }
                        continue;
                    }
                    // Hard permission / 404 Drive Not Found errors MUST fail loudly (Circuit Breaker safe!)
                    bail!(
                        "{}",
                        Self::format_google_api_hard_error(url, status.as_u16(), &err_text)
                    );
                }
                Err(e) => {
                    if attempt == 6 {
                        return Err(e.into());
                    }
                    let dur = Duration::from_millis(1000 * (attempt as u64 + 1));
                    if let Some(ctx) = abort_ctx {
                        if let Some(reason) = ctx.sleep_interruptible(dur).await {
                            return Ok(ControlledJsonOutcome::Aborted(reason));
                        }
                    } else {
                        tokio::time::sleep(dur).await;
                    }
                }
            }
        }
        bail!("Google API max retries exceeded for {}", url)
    }

    pub fn format_google_api_hard_error(url: &str, status: u16, err_text: &str) -> String {
        let low = err_text.to_ascii_lowercase();
        let is_gcp = url.contains("cloudresourcemanager.googleapis.com")
            || url.contains("iam.googleapis.com")
            || url.contains("serviceusage.googleapis.com");
        let is_org_group = url.contains("admin.googleapis.com")
            || url.contains("cloudidentity.googleapis.com")
            || url.contains("googleapis.com/groups/");

        if low.contains("access_token_scope_insufficient")
            || low.contains("insufficient authentication scopes")
        {
            if is_gcp {
                return "所选 OAuth 账号缺少 GCP 自动建号权限 (cloud-platform)。请点击右上角「+ 授权 GCP 建号账号」，完成带 cloud-platform 范围的 OAuth 授权后再试。".to_string();
            }
            if is_org_group {
                return "所选 OAuth 账号缺少域名组织群组管理权限。请点击右上角「+ 授权域名群组管理员」重新授权后再试。".to_string();
            }
            if url.contains("/permissions") {
                return "所选共享盘管理员账号缺少 Google Drive 完整读写权限 (drive)，请点击「+ 授权共享盘管理员」重新授权。".to_string();
            }
        }

        if low.contains("service_disabled") || low.contains("accessnotconfigured") {
            let activation_url = err_text
                .split_whitespace()
                .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | '.' | ')' | '(')))
                .find(|w| {
                    w.starts_with("https://console.developers.google.com/")
                        || w.starts_with("https://console.cloud.google.com/")
                });
            if let Some(link) = activation_url {
                return format!(
                    "OAuth 客户端所属 GCP 项目尚未启用该 Google Cloud API，请先打开控制台启用后等待 1 分钟重试：{}",
                    link
                );
            }
            return "OAuth 客户端所属 GCP 项目尚未启用所需的 Google Cloud API（Cloud Resource Manager / IAM / Service Usage），请先在 Google Cloud 控制台启用后重试。".to_string();
        }

        if low.contains("cannotshareteamdrivewithnongoogleaccounts")
            || low.contains("cannot share a shared drive with non google accounts")
        {
            return "Google 云端找不到该账号/SA（可能已在 Google Cloud 中被永久删除），无法加入共享盘；建议在账号列表执行「检测无效账号」并清理。".to_string();
        }

        let api_label = if is_gcp {
            "Google Cloud API"
        } else if is_org_group {
            "Google Admin/Group API"
        } else {
            "Google Drive API"
        };
        format!(
            "{} hard error HTTP {}: {}",
            api_label,
            status,
            err_text.chars().take(320).collect::<String>()
        )
    }

    /// Guarded PATCH helper with rate limiting, 401 refresh, and 429/5xx exponential backoff.
    /// Strictly refuses execution when `acc.read_only_lock` is enabled.
    pub(super) async fn patch_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        if acc.read_only_lock {
            bail!(
                "账号 '{}' 已开启只读保护锁 (read_only_lock)，禁止向 Google Drive 写入或移动文件。请先在账号管理中关闭只读锁或换绑读写账号。",
                acc.name
            );
        }
        let client = self.get_client();
        for attempt in 0..7u32 {
            self.acquire_rate_slot_for(acc).await;
            let token = self.get_access_token(acc, false).await?;
            let res = client
                .patch(url)
                .bearer_auth(&token)
                .query(query)
                .json(body)
                .send()
                .await;

            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let txt = resp.text().await.unwrap_or_default();
                        let val = if txt.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str(&txt).unwrap_or_else(|_| json!({}))
                        };
                        return Ok(val);
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(200..850);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(200..700);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    bail!(
                        "Google Drive PATCH error HTTP {}: {}",
                        status.as_u16(),
                        err_text.chars().take(320).collect::<String>()
                    );
                }
                Err(e) => {
                    if attempt == 6 {
                        return Err(e.into());
                    }
                    tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
                }
            }
        }
        bail!("Google Drive PATCH max retries exceeded for {}", url)
    }

    /// Guarded POST helper with rate limiting, 401 refresh, and 429/5xx exponential backoff.
    pub(super) async fn post_json_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        // Drive `read_only_lock` ONLY guards Google Drive write endpoints; never block GCP IAM or Org Group APIs.
        if acc.read_only_lock && url.starts_with("https://www.googleapis.com/drive/") {
            bail!(
                "账号 '{}' 已开启只读保护，禁止向 Google Drive 写入或修改权限。请先在账号管理中关闭只读保护或换绑读写账号。",
                acc.name
            );
        }
        let client = self.get_client();
        for attempt in 0..7u32 {
            self.acquire_rate_slot_for(acc).await;
            let token = self.get_access_token(acc, false).await?;
            let res = client
                .post(url)
                .bearer_auth(&token)
                .query(query)
                .json(body)
                .send()
                .await;

            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let txt = resp.text().await.unwrap_or_default();
                        let val = if txt.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str(&txt).unwrap_or_else(|_| json!({}))
                        };
                        return Ok(val);
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(200..850);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(200..700);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    bail!(
                        "{}",
                        Self::format_google_api_hard_error(url, status.as_u16(), &err_text)
                    );
                }
                Err(e) => {
                    if attempt == 6 {
                        return Err(e.into());
                    }
                    tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
                }
            }
        }
        bail!("Google API POST max retries exceeded for {}", url)
    }

    pub(super) async fn patch_json_generic_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let client = self.get_client();
        for attempt in 0..6u32 {
            self.acquire_rate_slot_for(acc).await;
            let token = self.get_access_token(acc, false).await?;
            let res = client
                .patch(url)
                .bearer_auth(&token)
                .query(query)
                .json(body)
                .send()
                .await;
            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let txt = resp.text().await.unwrap_or_default();
                        return Ok(if txt.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str(&txt).unwrap_or_else(|_| json!({}))
                        });
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(250..900);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(250..750);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    bail!(
                        "{}",
                        Self::format_google_api_hard_error(url, status.as_u16(), &err_text)
                    );
                }
                Err(e) => {
                    if attempt == 5 {
                        return Err(e.into());
                    }
                    tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
                }
            }
        }
        bail!("Google API PATCH max retries exceeded for {}", url)
    }

    pub(super) async fn delete_generic_with_retry(
        &self,
        acc: &GoogleAccount,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<()> {
        let client = self.get_client();
        for attempt in 0..6u32 {
            self.acquire_rate_slot_for(acc).await;
            let token = self.get_access_token(acc, false).await?;
            let res = client
                .delete(url)
                .bearer_auth(&token)
                .query(query)
                .send()
                .await;
            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() || status == StatusCode::NOT_FOUND {
                        return Ok(());
                    }
                    let err_text = resp.text().await.unwrap_or_default();
                    if status == StatusCode::UNAUTHORIZED && attempt < 2 {
                        let _ = self.get_access_token(acc, true).await;
                        continue;
                    }
                    if (status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS)
                        && (err_text.contains("rateLimitExceeded")
                            || err_text.contains("userRateLimitExceeded")
                            || status == StatusCode::TOO_MANY_REQUESTS)
                    {
                        let jitter = rand::thread_rng().gen_range(250..900);
                        let backoff_ms = ((1u64 << attempt.min(5)) * 1000).min(32_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    if status.is_server_error() {
                        let jitter = rand::thread_rng().gen_range(250..750);
                        let backoff_ms = ((1u64 << attempt.min(4)) * 1000).min(16_000) + jitter;
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    bail!(
                        "{}",
                        Self::format_google_api_hard_error(url, status.as_u16(), &err_text)
                    );
                }
                Err(e) => {
                    if attempt == 5 {
                        return Err(e.into());
                    }
                    tokio::time::sleep(Duration::from_millis(1000 * (attempt as u64 + 1))).await;
                }
            }
        }
        bail!("Google API DELETE max retries exceeded for {}", url)
    }

}
