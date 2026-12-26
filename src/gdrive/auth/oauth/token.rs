use crate::gdrive::auth::GdriveAuthClient;
use crate::gdrive::http::{read_bounded_bytes, BoundedBodyError, MAX_OAUTH_TOKEN_RESPONSE_BYTES};
use crate::models::GoogleAccount;
use anyhow::{anyhow, bail, Result};

pub(in crate::gdrive::auth) fn extract_sanitized_oauth_error_code(body: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error").and_then(|e| e.as_str()).map(|s| {
                s.trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(64)
                    .collect::<String>()
            })
        })
        .filter(|s| !s.is_empty())
}

impl GdriveAuthClient<'_> {
    /// Exchanges OAuth2 authorization `code` for `(access_token, refresh_token, granted_scope)`
    pub async fn exchange_oauth_code(
        &self,
        client_id: &str,
        client_secret: &str,
        redirect_uri: &str,
        code: &str,
    ) -> Result<(String, String, String)> {
        let client = self.inner.get_client();
        let token_url = self.inner.oauth_url("/token");
        let resp = client
            .post(&token_url)
            .form(&[
                ("client_id", client_id.trim()),
                ("client_secret", client_secret.trim()),
                ("code", code.trim()),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect_uri.trim()),
            ])
            .send()
            .await
            .map_err(|e| {
                anyhow::Error::new(e.without_url()).context(
                    "连接 Google OAuth2 令牌交换端点失败（若在国内网络请先在系统设置配置 Google 代理）",
                )
            })?;

        let status = resp.status();
        let bytes = match read_bounded_bytes(resp, MAX_OAUTH_TOKEN_RESPONSE_BYTES, None).await {
            Ok(b) => b,
            Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                bail!(
                    "OAuth2 令牌响应异常: {}",
                    BoundedBodyError::format_too_large(max_bytes, actual)
                );
            }
            Err(BoundedBodyError::Transport(e)) => {
                return Err(anyhow::Error::new(e).context("读取 OAuth2 令牌交换响应失败"));
            }
            Err(BoundedBodyError::Aborted(_)) => {
                bail!("OAuth2 令牌交换已取消");
            }
        };
        let body = String::from_utf8_lossy(&bytes);
        if !status.is_success() {
            let oauth_code = extract_sanitized_oauth_error_code(&body);
            tracing::warn!(
                status = status.as_u16(),
                oauth_error = oauth_code.as_deref().unwrap_or("unknown"),
                "OAuth2 authorization code exchange returned non-success status"
            );
            match oauth_code {
                Some(code) => bail!(
                    "OAuth2 授权码换取令牌失败 (HTTP {}, 错误码 {})",
                    status.as_u16(),
                    code
                ),
                None => bail!("OAuth2 授权码换取令牌失败 (HTTP {})", status.as_u16()),
            }
        }
        let val: serde_json::Value = serde_json::from_slice(&bytes)?;
        let access = val
            .get("access_token")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        let refresh = val
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("Google 未返回 refresh_token，请在授权页确保同意离线访问权限"))?
            .to_string();
        let granted_scope = val
            .get("scope")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        Ok((access, refresh, granted_scope))
    }

    pub(in crate::gdrive::auth) async fn refresh_oauth_token(
        &self,
        client: &reqwest::Client,
        acc: &GoogleAccount,
    ) -> Result<reqwest::Response> {
        #[cfg(test)]
        let oauth_token_uri = {
            let override_uri = self.inner.test_overrides.read().token_uri_override.clone();
            override_uri.unwrap_or_else(|| self.inner.oauth_url("/token"))
        };
        #[cfg(not(test))]
        let oauth_token_uri = self.inner.oauth_url("/token");

        client
            .post(&oauth_token_uri)
            .form(&[
                ("client_id", acc.client_id.as_str()),
                ("client_secret", acc.client_secret.as_str()),
                ("refresh_token", acc.refresh_token.as_str()),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await
            .map_err(|e| {
                anyhow::Error::new(e.without_url()).context("连接 Google OAuth2 令牌端点失败")
            })
    }
}
