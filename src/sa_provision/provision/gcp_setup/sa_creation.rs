use super::SaCreationBatchCtx;
use crate::models::{GoogleAccount, SaProvisionRunReport, SaProvisionStepLog};
use crate::sa_provision::helpers::{gentle_throttle_sleep, sanitize_error_for_log};
use crate::sa_provision::SaProvisionService;

impl SaProvisionService {
    pub(super) async fn create_sa_chunk(
        &self,
        batch: &SaCreationBatchCtx<'_>,
        chunk: &[String],
        sa_created_cursor: &mut usize,
        report: &mut SaProvisionRunReport,
    ) -> Vec<(String, String)> {
        let SaCreationBatchCtx {
            gcp_acc,
            project_id,
            total_planned,
            ctx,
        } = *batch;
        // Create all Service Accounts in this chunk first so Google IAM
        // eventual-consistency propagation completes naturally before key issuance.
        let mut pending_keys: Vec<(String, String)> = Vec::with_capacity(chunk.len());
        for sa_id in chunk {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            *sa_created_cursor += 1;
            self.update_job_progress(
                ctx.job_id,
                format!(
                    "阶段 1/2 创建 SA ({}/{})：{}",
                    *sa_created_cursor, total_planned, sa_id
                ),
                report.created_sa_count,
                Some(total_planned),
            );

            match self
                .gdrive
                .admin()
                .create_service_account(gcp_acc, project_id, sa_id, sa_id)
                .await
            {
                Ok(em) => {
                    pending_keys.push((sa_id.clone(), em));
                    if gentle_throttle_sleep(450, 200, Some(ctx.ctrl)).await {
                        report.cancelled = true;
                        break;
                    }
                }
                Err(e) => {
                    let msg = format!(
                        "创建 SA '{}' 失败: {}",
                        sa_id,
                        sanitize_error_for_log(&e.to_string())
                    );
                    self.emit_log("WARN", "AutoSA", msg.clone());
                    report.errors.push(msg.clone());
                    report.steps.push(SaProvisionStepLog {
                        stage: "sa_create".into(),
                        ok: false,
                        message: msg,
                    });
                    if gentle_throttle_sleep(1200, 300, Some(ctx.ctrl)).await {
                        report.cancelled = true;
                        break;
                    }
                }
            }
        }
        pending_keys
    }

    pub(super) async fn rollback_unpersisted_sas(
        &self,
        gcp_acc: &GoogleAccount,
        project_id: &str,
        unpersisted: &[(String, String)],
        reason: &str,
        report: &mut SaProvisionRunReport,
    ) {
        for (_, sa_email) in unpersisted {
            self.rollback_unpersisted_sa(gcp_acc, project_id, sa_email, reason, report)
                .await;
        }
    }

    pub(super) async fn rollback_unpersisted_sa(
        &self,
        gcp_acc: &GoogleAccount,
        project_id: &str,
        sa_email: &str,
        reason: &str,
        report: &mut SaProvisionRunReport,
    ) {
        match self
            .gdrive
            .admin()
            .delete_service_account(gcp_acc, project_id, sa_email)
            .await
        {
            Ok(()) => {
                let msg = format!(
                    "已回滚删除未落库的云端 SA '{}'（原因：{}）",
                    sa_email, reason
                );
                self.emit_log("INFO", "AutoSA", msg.clone());
                report.steps.push(SaProvisionStepLog {
                    stage: "sa_rollback".into(),
                    ok: true,
                    message: msg,
                });
            }
            Err(e) => {
                let msg = format!(
                    "回滚删除未落库 SA '{}' 失败（原因：{}）: {}",
                    sa_email,
                    reason,
                    sanitize_error_for_log(&e.to_string())
                );
                self.emit_log("WARN", "AutoSA", msg.clone());
                report.errors.push(msg.clone());
                report.steps.push(SaProvisionStepLog {
                    stage: "sa_rollback".into(),
                    ok: false,
                    message: msg,
                });
            }
        }
    }
}
