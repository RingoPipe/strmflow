use super::super::{GdriveAdminClient, ParsedServiceAccountJson};
use crate::models::GoogleAccount;
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use serde_json::json;

impl GdriveAdminClient<'_> {
    pub async fn list_project_service_accounts(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
    ) -> Result<Vec<String>> {
        let project_id = super::validate_gcp_project_id(project_id)?;
        let url = self
            .inner
            .iam_v1_url(&format!("/projects/{}/serviceAccounts", project_id));
        let mut emails = Vec::new();
        let mut pt = String::new();
        for _ in 0..10 {
            let mut q = vec![("pageSize", "100".to_string())];
            if !pt.is_empty() {
                q.push(("pageToken", pt.clone()));
            }
            let val = self.inner.get_json_with_retry(acc, &url, &q).await?;
            if let Some(arr) = val.get("accounts").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(em) = item.get("email").and_then(|v| v.as_str()) {
                        emails.push(em.to_string());
                    }
                }
            }
            pt = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if pt.is_empty() {
                break;
            }
        }
        Ok(emails)
    }

    pub async fn create_service_account(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        account_id: &str,
        display_name: &str,
    ) -> Result<String> {
        let project_id = super::validate_gcp_project_id(project_id)?;
        let account_id = super::validate_gcp_project_id(account_id)?;
        let url = self
            .inner
            .iam_v1_url(&format!("/projects/{}/serviceAccounts", project_id));
        let body = json!({
            "accountId": account_id,
            "serviceAccount": {
                "displayName": display_name,
            }
        });
        let val = self
            .inner
            .post_json_with_retry(acc, &url, &[], &body)
            .await?;
        let email = val
            .get("email")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{}@{}.iam.gserviceaccount.com", account_id, project_id));
        Ok(email)
    }

    pub async fn create_service_account_key(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        sa_email: &str,
    ) -> Result<ParsedServiceAccountJson> {
        let pid = super::validate_gcp_project_id(project_id)?;
        let em = super::validate_email_identifier(sa_email, "Service Account 邮箱")?;
        let encoded_em = super::encode_admin_path_segment(em);
        let url = self.inner.iam_v1_url(&format!(
            "/projects/{}/serviceAccounts/{}/keys",
            pid, encoded_em
        ));
        let body = json!({
            "privateKeyType": "TYPE_GOOGLE_CREDENTIALS_FILE",
            "keyAlgorithm": "KEY_ALG_RSA_2048",
        });
        let val = self
            .inner
            .post_json_with_retry(acc, &url, &[], &body)
            .await?;
        let b64 = val
            .get("privateKeyData")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("IAM 未返回 privateKeyData"))?;
        let raw_bytes = BASE64_STANDARD
            .decode(b64.trim())
            .context("Base64 解码 SA 私钥失败")?;
        let parsed: ParsedServiceAccountJson =
            serde_json::from_slice(&raw_bytes).context("解析 SA 私钥 JSON 失败")?;
        Ok(parsed)
    }

    /// Permanently deletes a user-created GCP Service Account (NEVER deletes the GCP project or system SAs).
    pub async fn delete_service_account(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        sa_email: &str,
    ) -> Result<()> {
        let em = sa_email.trim();
        let pid = match super::validate_gcp_project_id(project_id) {
            Ok(p) => p,
            Err(_) => bail!("安全拦截：拒绝删除非用户自建的 Service Account（{}）", em),
        };
        if !super::is_user_managed_sa_email(em) {
            bail!("安全拦截：拒绝删除非用户自建的 Service Account（{}）", em);
        }
        let encoded_em = super::encode_admin_path_segment(em);
        let url = self
            .inner
            .iam_v1_url(&format!("/projects/{}/serviceAccounts/{}", pid, encoded_em));
        self.inner.delete_generic_with_retry(acc, &url, &[]).await
    }
}
