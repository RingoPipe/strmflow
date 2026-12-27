use crate::models::GcpProjectBrief;
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};

fn should_inspect_project(
    project_id: &str,
    target_pid: Option<&str>,
    auto_inspect_all: bool,
) -> bool {
    match target_pid {
        Some(pid) => project_id == pid,
        None => auto_inspect_all,
    }
}

impl SaProvisionService {
    /// Lists active GCP projects for `gcp_account_id`. If `inspect_project_id` is given (or if there is <= 3 projects),
    /// enriches with `existing_sa_count` and `drive_api_enabled` so the UI can render anti-abuse warnings upfront.
    pub async fn list_gcp_projects_with_stats(
        &self,
        gcp_account_id: &str,
        inspect_project_id: Option<&str>,
    ) -> Result<Vec<GcpProjectBrief>> {
        let acc = self
            .db
            .get_account(gcp_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("GCP 建号账号不存在"))?;
        if acc.is_service_account() {
            bail!("GCP 建号账号必须为人类 OAuth 账号（授权模式需含 GCP SA 自动签发权限）");
        }
        let mut projects = self
            .gdrive
            .admin()
            .list_gcp_projects(&acc)
            .await
            .map_err(|e| anyhow!("{}", sanitize_error_for_log(&format!("{:#}", e))))?;
        let target_pid = inspect_project_id.map(str::trim).filter(|s| !s.is_empty());
        let auto_inspect_all = projects.len() <= 3;

        for p in &mut projects {
            if !should_inspect_project(&p.project_id, target_pid, auto_inspect_all) {
                continue;
            }
            match self
                .gdrive
                .admin()
                .list_project_service_accounts(&acc, &p.project_id)
                .await
            {
                Ok(sas) => {
                    p.existing_sa_count = Some(sas.len());
                }
                Err(err) => {
                    tracing::debug!(
                        project_id = %p.project_id,
                        error = %sanitize_error_for_log(&format!("{:#}", err)),
                        "Skipping existing SA count enrichment for GCP project"
                    );
                }
            }
            match self
                .gdrive
                .admin()
                .is_gcp_service_enabled(&acc, &p.project_id, "drive.googleapis.com")
                .await
            {
                Ok(enabled) => {
                    p.drive_api_enabled = Some(enabled);
                }
                Err(err) => {
                    tracing::debug!(
                        project_id = %p.project_id,
                        error = %sanitize_error_for_log(&format!("{:#}", err)),
                        "Skipping Drive API enabled enrichment for GCP project"
                    );
                }
            }
        }
        Ok(projects)
    }
}

#[cfg(test)]
mod tests {
    use super::should_inspect_project;

    #[test]
    fn should_inspect_project_respects_explicit_target_and_auto_flag() {
        assert!(should_inspect_project("proj-a", Some("proj-a"), false));
        assert!(!should_inspect_project("proj-b", Some("proj-a"), true));
        assert!(should_inspect_project("proj-b", None, true));
        assert!(!should_inspect_project("proj-b", None, false));
    }
}
