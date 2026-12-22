use super::{CleanupFailureTracker, CleanupJobCtx};
use crate::models::{
    GcpSaCleanupItem, GoogleAccount, SaCleanupReport, SaCleanupReq, SaProvisionStepLog,
};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::{HashMap, HashSet};

impl SaProvisionService {
    pub(super) async fn cleanup_stage_3_gcp_sas(
        &self,
        req: &SaCleanupReq,
        target_sa_accounts: &[GoogleAccount],
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> Result<()> {
        let errors_before = report.errors.len();
        let gcp_acc = self
            .db
            .get_account(req.gcp_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("阶段 3（GCP 云端 SA 清理）请选择 GCP 建号账号（角色 A）"))?;
        if target_sa_accounts.is_empty() {
            bail!("阶段 3（GCP 云端 SA 清理）未找到任何目标 Service Account");
        }

        let by_project =
            Self::group_user_managed_sas_by_project(target_sa_accounts, failure_tracker, report);
        let mut existing_by_project: HashMap<String, Result<HashSet<String>, String>> =
            HashMap::new();
        for pid in by_project.keys() {
            match self
                .gdrive
                .admin()
                .list_project_service_accounts(&gcp_acc, pid)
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

        let total_gcp_targets: usize = by_project.values().map(|v| v.len()).sum();
        let mut done_gcp = 0usize;
        for (pid, emails) in by_project {
            match existing_by_project.get(&pid) {
                Some(Ok(cloud_set)) => {
                    for em in emails {
                        let exists = cloud_set.contains(&em.to_lowercase());
                        if !self
                            .cleanup_delete_single_gcp_sa(
                                &gcp_acc,
                                &pid,
                                em,
                                exists,
                                req.dry_run,
                                total_gcp_targets,
                                &mut done_gcp,
                                ctx,
                                failure_tracker,
                                report,
                            )
                            .await
                        {
                            break;
                        }
                    }
                }
                Some(Err(list_err)) => {
                    for em in emails {
                        failure_tracker.block_email(&em);
                        report.gcp_sas.push(GcpSaCleanupItem {
                            project_id: pid.clone(),
                            sa_email: em,
                            exists_in_gcp: true,
                            deleted: false,
                            error: format!("查询项目 SA 列表失败，云端状态未知: {}", list_err),
                        });
                    }
                }
                None => {
                    for em in emails {
                        failure_tracker.block_email(&em);
                        report.gcp_sas.push(GcpSaCleanupItem {
                            project_id: pid.clone(),
                            sa_email: em,
                            exists_in_gcp: true,
                            deleted: false,
                            error: "未能获取项目 SA 列表，云端状态未知".into(),
                        });
                    }
                }
            }
            if report.cancelled {
                break;
            }
        }

        let stage_ok = report.errors.len() == errors_before;
        report.steps.push(SaProvisionStepLog {
            stage: "gcp_sa_delete".into(),
            ok: stage_ok,
            message: if req.dry_run {
                format!(
                    "GCP 云端 SA 预览：确认云端存在 {} 个待删除 SA（保留 GCP 项目本身不动）",
                    report.gcp_sas_matched
                )
            } else {
                format!(
                    "GCP 云端 SA 删除完成：已删除 {} / {} 个（GCP 项目本身已保留）",
                    report.gcp_sas_deleted, report.gcp_sas_matched
                )
            },
        });
        Ok(())
    }

    fn group_user_managed_sas_by_project(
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

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_delete_single_gcp_sa(
        &self,
        gcp_acc: &GoogleAccount,
        pid: &str,
        em: String,
        exists: bool,
        dry_run: bool,
        total_gcp_targets: usize,
        done_gcp: &mut usize,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> bool {
        if exists {
            report.gcp_sas_matched += 1;
        }
        if dry_run || !exists {
            report.gcp_sas.push(GcpSaCleanupItem {
                project_id: pid.to_string(),
                sa_email: em,
                exists_in_gcp: exists,
                deleted: false,
                error: if exists {
                    String::new()
                } else {
                    "云端已不存在（跳过）".into()
                },
            });
            return true;
        }

        if ctx.is_cancelled().await {
            report.cancelled = true;
            return false;
        }
        *done_gcp += 1;
        ctx.update_progress(
            self,
            format!(
                "阶段 3 · 删除 GCP 云端 SA ({}/{})：{}",
                *done_gcp, total_gcp_targets, em
            ),
            *done_gcp,
            Some(total_gcp_targets),
        );
        match self
            .gdrive
            .admin()
            .delete_service_account(gcp_acc, pid, &em)
            .await
        {
            Ok(()) => {
                report.gcp_sas_deleted += 1;
                report.gcp_sas.push(GcpSaCleanupItem {
                    project_id: pid.to_string(),
                    sa_email: em,
                    exists_in_gcp: true,
                    deleted: true,
                    error: String::new(),
                });
            }
            Err(e) => {
                failure_tracker.block_email(&em);
                let emsg = e.to_string();
                report
                    .errors
                    .push(format!("删除 GCP SA {} 失败: {}", em, emsg));
                report.gcp_sas.push(GcpSaCleanupItem {
                    project_id: pid.to_string(),
                    sa_email: em,
                    exists_in_gcp: true,
                    deleted: false,
                    error: emsg,
                });
            }
        }
        if gentle_throttle_sleep(450, 150, ctx.ctrl.map(std::sync::Arc::as_ref)).await {
            report.cancelled = true;
            return false;
        }
        true
    }
}
