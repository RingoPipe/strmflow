mod delete;
mod discovery;

use self::delete::{GcpSaDeleteProgress, GcpSaDeleteTarget};
use super::{CleanupJobCtx, CleanupRunOutput};
use crate::models::{GoogleAccount, SaCleanupReq, SaProvisionStepLog};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};

impl SaProvisionService {
    pub(super) async fn cleanup_stage_3_gcp_sas(
        &self,
        req: &SaCleanupReq,
        target_sa_accounts: &[GoogleAccount],
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) -> Result<()> {
        let errors_before = out.report.errors.len();
        let gcp_acc = self
            .db
            .get_account(req.gcp_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("阶段 3（GCP 云端 SA 清理）请选择 GCP 建号账号（角色 A）"))?;
        if target_sa_accounts.is_empty() {
            bail!("阶段 3（GCP 云端 SA 清理）未找到任何目标 Service Account");
        }

        let by_project = Self::group_user_managed_sas_by_project(
            target_sa_accounts,
            out.failure_tracker,
            out.report,
        );
        let existing_by_project = self
            .list_existing_gcp_sas_by_project(&gcp_acc, by_project.keys(), out.report)
            .await;

        let mut progress = GcpSaDeleteProgress {
            total: by_project.values().map(Vec::len).sum(),
            done: 0,
        };
        for (pid, emails) in by_project {
            match existing_by_project.get(&pid) {
                Some(Ok(cloud_set)) => {
                    for em in emails {
                        let exists = cloud_set.contains(&em.to_lowercase());
                        if !self
                            .cleanup_delete_single_gcp_sa(
                                &gcp_acc,
                                GcpSaDeleteTarget {
                                    pid: &pid,
                                    email: em,
                                    exists,
                                    dry_run: req.dry_run,
                                },
                                &mut progress,
                                ctx,
                                out,
                            )
                            .await
                        {
                            break;
                        }
                    }
                }
                Some(Err(list_err)) => {
                    Self::record_unlisted_project_sas(
                        &pid,
                        emails,
                        format!("查询项目 SA 列表失败，云端状态未知: {}", list_err),
                        out,
                    );
                }
                None => {
                    Self::record_unlisted_project_sas(
                        &pid,
                        emails,
                        "未能获取项目 SA 列表，云端状态未知".into(),
                        out,
                    );
                }
            }
            if out.report.cancelled {
                break;
            }
        }

        let stage_ok = out.report.errors.len() == errors_before;
        out.report.steps.push(SaProvisionStepLog {
            stage: "gcp_sa_delete".into(),
            ok: stage_ok,
            message: if req.dry_run {
                format!(
                    "GCP 云端 SA 预览：确认云端存在 {} 个待删除 SA（保留 GCP 项目本身不动）",
                    out.report.gcp_sas_matched
                )
            } else {
                format!(
                    "GCP 云端 SA 删除完成：已删除 {} / {} 个（GCP 项目本身已保留）",
                    out.report.gcp_sas_deleted, out.report.gcp_sas_matched
                )
            },
        });
        Ok(())
    }
}
