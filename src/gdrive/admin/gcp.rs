use super::super::GoogleDriveHub;
use crate::models::{GcpProjectBrief, GoogleAccount};
use anyhow::{bail, Result};
use serde_json::json;
use std::time::Duration;

impl GoogleDriveHub {
    pub async fn list_gcp_projects(&self, acc: &GoogleAccount) -> Result<Vec<GcpProjectBrief>> {
        let val = self
            .get_json_with_retry(
                acc,
                "https://cloudresourcemanager.googleapis.com/v1/projects",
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

    /// Sanitizes a GCP project display name (`4..=30` chars, only ASCII letters, digits, spaces, `'`, `-`, `!`).
    pub fn sanitize_gcp_project_display_name(raw: &str, fallback_project_id: &str) -> String {
        let mut s: String = raw
            .trim()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, ' ' | '\'' | '-' | '!') {
                    c
                } else {
                    ' '
                }
            })
            .collect();
        while s.contains("  ") {
            s = s.replace("  ", " ");
        }
        s = s.trim().to_string();
        if s.len() > 30 {
            s.truncate(30);
            s = s.trim().to_string();
        }
        if s.len() < 4 {
            let mut fb: String = fallback_project_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            if fb.len() < 4 {
                fb = "StrmFlow SA Pool".to_string();
            } else if fb.len() > 30 {
                fb.truncate(30);
            }
            return fb;
        }
        s
    }

    /// Returns true ONLY for user-created GCP Service Accounts (`<name>@<project>.iam.gserviceaccount.com`),
    /// strictly excluding Google-managed default/system service accounts (Compute, AppEngine, etc.).
    pub fn is_user_managed_sa_email(email: &str) -> bool {
        let low = email.trim().to_lowercase();
        let Some((local, domain)) = low.split_once('@') else {
            return false;
        };
        if local.is_empty() {
            return false;
        }
        let Some(proj) = domain.strip_suffix(".iam.gserviceaccount.com") else {
            return false;
        };
        if proj.is_empty() || proj.contains('.') {
            return false;
        }
        // Reject Google-managed service agent domains/prefixes
        if local.starts_with("service-") || proj.starts_with("gcp-sa-") {
            return false;
        }
        true
    }

    /// Extracts `<project_id>` from `<name>@<project_id>.iam.gserviceaccount.com`.
    pub fn extract_gcp_project_from_sa_email(email: &str) -> Option<String> {
        if !Self::is_user_managed_sa_email(email) {
            return None;
        }
        let low = email.trim().to_lowercase();
        let (_, domain) = low.split_once('@')?;
        let proj = domain.strip_suffix(".iam.gserviceaccount.com")?;
        if proj.is_empty() {
            None
        } else {
            Some(proj.to_string())
        }
    }

    /// Returns true if `group_email` is a consumer free `@googlegroups.com` address (no official REST API for members).
    pub fn is_free_google_group_email(email: &str) -> bool {
        email.trim().to_lowercase().ends_with("@googlegroups.com")
    }

    /// Builds direct `https://groups.google.com/g/<group-prefix>/members` URL for a `@googlegroups.com` group.
    pub fn free_google_group_manage_url(email: &str) -> String {
        let low = email.trim().to_lowercase();
        if let Some(prefix) = low.strip_suffix("@googlegroups.com") {
            if !prefix.is_empty() {
                return format!("https://groups.google.com/g/{}/members", prefix);
            }
        }
        "https://groups.google.com/my-groups".to_string()
    }

    pub async fn create_gcp_project(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        display_name: &str,
    ) -> Result<String> {
        let safe_name = Self::sanitize_gcp_project_display_name(display_name, project_id);
        let body = json!({
            "projectId": project_id,
            "name": safe_name,
        });
        let op = self
            .post_json_with_retry(
                acc,
                "https://cloudresourcemanager.googleapis.com/v1/projects",
                &[],
                &body,
            )
            .await?;
        if op.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Ok(project_id.to_string());
        }
        let op_name = op
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if !op_name.is_empty() {
            let poll_url = format!(
                "https://cloudresourcemanager.googleapis.com/v1/{}",
                op_name.trim_start_matches('/')
            );
            for _ in 0..25 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let st = self.get_json_with_retry(acc, &poll_url, &[]).await?;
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

    pub async fn is_gcp_service_enabled(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        service_name: &str,
    ) -> Result<bool> {
        let url = format!(
            "https://serviceusage.googleapis.com/v1/projects/{}/services/{}",
            project_id, service_name
        );
        let val = self.get_json_with_retry(acc, &url, &[]).await?;
        Ok(val
            .get("state")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("ENABLED"))
            .unwrap_or(false))
    }

    pub async fn enable_gcp_service(
        &self,
        acc: &GoogleAccount,
        project_id: &str,
        service_name: &str,
    ) -> Result<()> {
        let url = format!(
            "https://serviceusage.googleapis.com/v1/projects/{}/services/{}:enable",
            project_id, service_name
        );
        let op = self
            .post_json_with_retry(acc, &url, &[], &json!({}))
            .await?;
        if op.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Ok(());
        }
        if let Some(op_name) = op.get("name").and_then(|v| v.as_str()) {
            let poll_url = format!(
                "https://serviceusage.googleapis.com/v1/{}",
                op_name.trim_start_matches('/')
            );
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if let Ok(st) = self.get_json_with_retry(acc, &poll_url, &[]).await {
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
