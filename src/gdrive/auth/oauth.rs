use super::GdriveAuthClient;
use crate::models::GoogleAccount;
use anyhow::{anyhow, bail, Context, Result};

pub fn oauth_scope_for_mode(scope_mode: &str) -> &'static str {
    match scope_mode {
        "readwrite" => "https://www.googleapis.com/auth/drive",
        "gcp_sa_builder" => {
            "https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/userinfo.email"
        }
        "org_group_admin" => {
            "https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/apps.groups.settings https://www.googleapis.com/auth/cloud-identity.groups https://www.googleapis.com/auth/userinfo.email"
        }
        "full_admin_all" => {
            "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/apps.groups.settings https://www.googleapis.com/auth/cloud-identity.groups https://www.googleapis.com/auth/userinfo.email"
        }
        _ => "https://www.googleapis.com/auth/drive.readonly",
    }
}

/// Resolves final space-delimited Google OAuth2 scope string from either an explicit
/// `custom_scopes` list (used by composable re-authorization in Edit Account) or legacy `scope_mode`.
pub fn resolve_oauth_scopes(scope_mode: &str, custom_scopes: &[String]) -> String {
    let mut scopes: Vec<String> = Vec::new();
    for raw in custom_scopes {
        for tok in raw.split_whitespace() {
            let t = tok.trim();
            if t.is_empty() {
                continue;
            }
            if !scopes.iter().any(|s| s.eq_ignore_ascii_case(t)) {
                scopes.push(t.to_string());
            }
        }
    }
    if !scopes.is_empty() {
        const EMAIL_SCOPE: &str = "https://www.googleapis.com/auth/userinfo.email";
        if !scopes.iter().any(|s| s.eq_ignore_ascii_case(EMAIL_SCOPE)) {
            scopes.push(EMAIL_SCOPE.to_string());
        }
        return scopes.join(" ");
    }
    oauth_scope_for_mode(scope_mode).to_string()
}

/// Generates Google OAuth2 online authorization URL.
pub fn build_oauth_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    scope_mode: &str,
    state_token: &str,
) -> Result<String> {
    build_oauth_authorize_url_with_options(
        client_id,
        redirect_uri,
        scope_mode,
        &[],
        "",
        state_token,
    )
}

/// Generates Google OAuth2 authorization URL with optional custom scopes and `login_hint`.
pub fn build_oauth_authorize_url_with_options(
    client_id: &str,
    redirect_uri: &str,
    scope_mode: &str,
    custom_scopes: &[String],
    login_hint: &str,
    state_token: &str,
) -> Result<String> {
    let scope = resolve_oauth_scopes(scope_mode, custom_scopes);
    let mut u = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth")?;
    {
        let mut qp = u.query_pairs_mut();
        qp.append_pair("client_id", client_id.trim())
            .append_pair("redirect_uri", redirect_uri.trim())
            .append_pair("response_type", "code")
            .append_pair("scope", &scope)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", state_token);
        if !login_hint.trim().is_empty() {
            qp.append_pair("login_hint", login_hint.trim());
        }
    }
    Ok(u.to_string())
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
            .context(
                "连接 Google OAuth2 令牌交换端点失败（若在国内网络请先在系统设置配置 Google 代理）",
            )?;

        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            tracing::warn!(
                status = status.as_u16(),
                body_snippet = %crate::outbound::truncate_body_for_log(&body, 256),
                "OAuth2 authorization code exchange returned non-success status"
            );
            let oauth_code = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| {
                    v.get("error")
                        .and_then(|e| e.as_str())
                        .map(|s| s.trim().to_string())
                })
                .filter(|s| !s.is_empty());
            match oauth_code {
                Some(code) => bail!(
                    "OAuth2 授权码换取令牌失败 (HTTP {}, 错误码 {})",
                    status.as_u16(),
                    code
                ),
                None => bail!("OAuth2 授权码换取令牌失败 (HTTP {})", status.as_u16()),
            }
        }
        let val: serde_json::Value = serde_json::from_str(&body)?;
        let access = val
            .get("access_token")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let refresh = val
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Google 未返回 refresh_token，请在授权页确保同意离线访问权限"))?
            .to_string();
        let granted_scope = val
            .get("scope")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        Ok((access, refresh, granted_scope))
    }

    pub(super) async fn refresh_oauth_token(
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
            .context("连接 Google OAuth2 令牌端点失败")
    }

    pub async fn fetch_account_email(&self, acc: &GoogleAccount) -> Result<String> {
        let about_url = self.inner.api_url("/drive/v3/about");
        match self
            .inner
            .get_json_with_retry(
                acc,
                &about_url,
                &[("fields", "user(emailAddress,displayName)".to_string())],
            )
            .await
        {
            Ok(val) => {
                let email = val
                    .pointer("/user/emailAddress")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if !email.is_empty() {
                    return Ok(email);
                }
            }
            Err(e) => {
                if super::super::classify_error(&e.to_string())
                    == super::super::PoolErrorKind::RateLimited
                {
                    return Err(e);
                }
            }
        }
        // Fallback for non-Drive scopes (e.g. gcp_sa_builder / org_group_admin with userinfo.email)
        let userinfo_url = self.inner.api_url("/oauth2/v2/userinfo");
        let val = self
            .inner
            .get_json_with_retry(acc, &userinfo_url, &[])
            .await?;
        Ok(val
            .get("email")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string())
    }
}
