use crate::gdrive::auth::GdriveAuthClient;
use crate::models::GoogleAccount;
use anyhow::Result;

impl GdriveAuthClient<'_> {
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
                    .map(str::trim)
                    .unwrap_or_default()
                    .to_string();
                if !email.is_empty() {
                    return Ok(email);
                }
            }
            Err(e) => {
                if matches!(
                    crate::gdrive::classify_error(&e.to_string()),
                    crate::gdrive::PoolErrorKind::RateLimited
                        | crate::gdrive::PoolErrorKind::AuthDead
                ) {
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
            .map(str::trim)
            .unwrap_or_default()
            .to_string())
    }
}
