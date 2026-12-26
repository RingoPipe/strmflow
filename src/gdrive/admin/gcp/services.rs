use super::super::GdriveAdminClient;
use crate::models::GoogleAccount;
use anyhow::{bail, Result};
use serde_json::json;
use std::time::Duration;

impl GdriveAdminClient<'_> {
    pub async fn is_gcp_service_enabled(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        service_name: &str,
    ) -> Result<bool> {
        let project_id = super::super::validate_gcp_project_id(project_id)?;
        let service_name = super::super::validate_gcp_service_name(service_name)?;
        let url = self.inner.service_usage_v1_url(&format!(
            "/projects/{}/services/{}",
            project_id, service_name
        ));
        let val = self.inner.get_json_with_retry(acc, &url, &[]).await?;
        Ok(val
            .get("state")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("ENABLED")))
    }

    pub async fn enable_gcp_service(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        service_name: &str,
    ) -> Result<()> {
        let project_id = super::super::validate_gcp_project_id(project_id)?;
        let service_name = super::super::validate_gcp_service_name(service_name)?;
        let url = self.inner.service_usage_v1_url(&format!(
            "/projects/{}/services/{}:enable",
            project_id, service_name
        ));
        let op = self
            .inner
            .post_json_with_retry(acc, &url, &[], &json!({}))
            .await?;
        if op.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
            if let Some(err) = op.get("error") {
                bail!("启用 {} 失败: {}", service_name, err);
            }
            return Ok(());
        }
        if let Some(op_name) = op.get("name").and_then(|v| v.as_str()) {
            let safe_op = super::super::validate_gcp_operation_name(op_name)?;
            let poll_url = self.inner.service_usage_v1_url(&format!("/{}", safe_op));
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if let Ok(st) = self.inner.get_json_with_retry(acc, &poll_url, &[]).await {
                    if st.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
                        if let Some(err) = st.get("error") {
                            bail!("启用 {} 失败: {}", service_name, err);
                        }
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}
