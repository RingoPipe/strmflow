use super::super::GdriveAdminClient;
use super::helpers::sanitize_gcp_project_display_name;
use crate::models::{GcpProjectBrief, GoogleAccount};
use anyhow::{bail, Result};
use serde_json::json;
use std::time::Duration;

impl GdriveAdminClient<'_> {
    pub async fn list_gcp_projects(&self, acc: &GoogleAccount) -> Result<Vec<GcpProjectBrief>> {
        let url = self.inner.cloud_resource_manager_v1_url("/projects");
        let val = self
            .inner
            .get_json_with_retry(
                acc,
                &url,
                &[
                    ("filter", "lifecycleState:ACTIVE".to_string()),
                    ("pageSize", "100".to_string()),
                ],
            )
            .await?;
        let mut out = Vec::new();
        if let Some(arr) = val.get("projects").and_then(|v| v.as_array()) {
            for p in arr {
                let pid = p
                    .get("projectId")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if pid.is_empty() {
                    continue;
                }
                out.push(GcpProjectBrief {
                    project_id: pid,
                    name: p
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    lifecycle_state: p
                        .get("lifecycleState")
                        .and_then(|v| v.as_str())
                        .unwrap_or("ACTIVE")
                        .to_string(),
                    existing_sa_count: None,
                    drive_api_enabled: None,
                });
            }
        }
        Ok(out)
    }

    pub async fn create_gcp_project(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        display_name: &str,
    ) -> Result<String> {
        let project_id = super::super::validate_gcp_project_id(project_id)?;
        let safe_name = sanitize_gcp_project_display_name(display_name, project_id);
        let body = json!({
            "projectId": project_id,
            "name": safe_name,
        });
        let create_url = self.inner.cloud_resource_manager_v1_url("/projects");
        let op = self
            .inner
            .post_json_with_retry(acc, &create_url, &[], &body)
            .await?;
        if op.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
            if let Some(err) = op.get("error") {
                bail!("创建 GCP 项目失败: {}", err);
            }
            return Ok(project_id.to_string());
        }
        let op_name = op
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if !op_name.is_empty() {
            let safe_op = super::super::validate_gcp_operation_name(&op_name)?;
            let poll_url = self
                .inner
                .cloud_resource_manager_v1_url(&format!("/{}", safe_op));
            for _ in 0..25 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let st = self.inner.get_json_with_retry(acc, &poll_url, &[]).await?;
                if st.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
                    if let Some(err) = st.get("error") {
                        bail!("创建 GCP 项目失败: {}", err);
                    }
                    return Ok(project_id.to_string());
                }
            }
        }
        Ok(project_id.to_string())
    }
}
