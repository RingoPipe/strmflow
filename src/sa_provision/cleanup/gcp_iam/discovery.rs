use super::super::{CleanupFailureTracker, CleanupJobCtx};
use crate::models::{GoogleAccount, SaCleanupReport};
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;
use std::collections::{BTreeMap, HashMap, HashSet};

impl SaProvisionService {
    pub(super) fn group_user_managed_sas_by_project(
        target_sa_accounts: &[GoogleAccount],
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> BTreeMap<String, Vec<String>> {
        let mut by_project: BTreeMap<String, Vec<String>> = BTreeMap::new();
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
        dry_run: bool,
        ctx: &CleanupJobCtx<'_>,
        report: &mut SaCleanupReport,
    ) -> HashMap<String, Result<HashSet<String>, String>> {
        let mut existing_by_project: HashMap<String, Result<HashSet<String>, String>> =
            HashMap::new();
        for pid in project_ids {
            if !dry_run && ctx.is_cancelled().await {
                report.cancelled = true;
                break;
            }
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
                    let emsg = sanitize_error_for_log(&e.to_string());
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

#[cfg(test)]
mod tests {
    use crate::models::{GoogleAccount, GoogleAuthType, SaCleanupReport};
    use crate::sa_provision::cleanup::context::CleanupFailureTracker;
    use crate::sa_provision::SaProvisionService;
    use chrono::Utc;

    fn make_sa(id: &str, email: &str, project_id: &str) -> GoogleAccount {
        GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: email.into(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: project_id.into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn test_group_user_managed_sas_by_project_explicit_inferred_and_system_skip() {
        let accounts = vec![
            make_sa("sa-1", "sf-sa-1@proj-a.iam.gserviceaccount.com", "proj-a"),
            make_sa("sa-2", "sf-sa-2@proj-b.iam.gserviceaccount.com", "   "),
            make_sa(
                "sys-1",
                "12345-compute@developer.gserviceaccount.com",
                "proj-a",
            ),
            make_sa("sys-2", "proj-a@appspot.gserviceaccount.com", "proj-a"),
        ];
        let mut tracker = CleanupFailureTracker::default();
        let mut report = SaCleanupReport::default();

        let grouped = SaProvisionService::group_user_managed_sas_by_project(
            &accounts,
            &mut tracker,
            &mut report,
        );
        assert_eq!(
            grouped.get("proj-a").unwrap(),
            &vec!["sf-sa-1@proj-a.iam.gserviceaccount.com".to_string()]
        );
        assert_eq!(
            grouped.get("proj-b").unwrap(),
            &vec!["sf-sa-2@proj-b.iam.gserviceaccount.com".to_string()]
        );
        assert_eq!(report.errors.len(), 2);
        assert!(tracker.is_email_blocked("12345-compute@developer.gserviceaccount.com"));
        assert!(tracker.is_email_blocked("proj-a@appspot.gserviceaccount.com"));
        assert!(!tracker.is_email_blocked("sf-sa-1@proj-a.iam.gserviceaccount.com"));
    }
}
