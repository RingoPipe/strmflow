use super::super::CleanupFailureTracker;
use crate::models::{GoogleAccount, SaCleanupReport};
use crate::sa_provision::SaProvisionService;
use std::collections::{HashMap, HashSet};

impl SaProvisionService {
    pub(super) fn group_user_managed_sas_by_project(
        target_sa_accounts: &[GoogleAccount],
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> HashMap<String, Vec<String>> {
        let mut by_project: HashMap<String, Vec<String>> = HashMap::new();
        for acc in target_sa_accounts {
            let em = acc.email.trim().to_string();
            if !crate::gdrive::is_user_managed_sa_email(&em) {
                failure_tracker.block_email(&em);
                report.errors.push(format!(
                    "安全跳过非用户自建 SA（{}），避免误删 Google 系统账号",
                    em
                ));
                continue;
            }
            let pid = if !acc.sa_project_id.trim().is_empty() {
                acc.sa_project_id.trim().to_string()
            } else if let Some(inferred) = crate::gdrive::extract_gcp_project_from_sa_email(&em) {
                inferred
            } else {
                failure_tracker.block_email(&em);
                report
                    .errors
                    .push(format!("无法推断 SA {} 所属的 GCP 项目 ID，已跳过", em));
                continue;
            };
            by_project.entry(pid).or_default().push(em);
        }
        by_project
    }

    pub(super) async fn list_existing_gcp_sas_by_project<'a>(
        &self,
        gcp_acc: &GoogleAccount,
        project_ids: impl IntoIterator<Item = &'a String>,
        report: &mut SaCleanupReport,
    ) -> HashMap<String, Result<HashSet<String>, String>> {
        let mut existing_by_project: HashMap<String, Result<HashSet<String>, String>> =
            HashMap::new();
        for pid in project_ids {
            match self
                .gdrive
                .admin()
                .list_project_service_accounts(gcp_acc, pid)
                .await
            {
                Ok(list) => {
                    existing_by_project.insert(
                        pid.clone(),
                        Ok(list.into_iter().map(|s| s.trim().to_lowercase()).collect()),
                    );
                }
                Err(e) => {
                    let emsg = e.to_string();
                    report
                        .errors
                        .push(format!("查询 GCP 项目 {} 内 SA 列表失败: {}", pid, emsg));
                    existing_by_project.insert(pid.clone(), Err(emsg));
                }
            }
        }
        existing_by_project
    }
}
