use super::super::SaCreationBatchCtx;
use crate::gdrive::ParsedServiceAccountJson;
use crate::models::{SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog};
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;
use chrono::Utc;

pub(super) struct PendingSaPersist<'a> {
    pub(super) req: &'a SaProvisionRunReq,
    pub(super) batch: &'a SaCreationBatchCtx<'a>,
    pub(super) sa_id: &'a str,
    pub(super) sa_email: &'a str,
    pub(super) remaining_pending: &'a [(String, String)],
    pub(super) parsed: &'a ParsedServiceAccountJson,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PersistSaOutcome {
    Persisted,
    ValidationFailed,
    DbWriteFailed,
}

impl SaProvisionService {
    pub(super) async fn validate_and_persist_sa_key(
        &self,
        target: PendingSaPersist<'_>,
        created_ids: &mut Vec<String>,
        report: &mut SaProvisionRunReport,
    ) -> PersistSaOutcome {
        let SaCreationBatchCtx {
            gcp_acc,
            project_id,
            total_planned,
            ctx,
        } = *target.batch;

        let acc =
            Self::build_provisioned_sa_account(target.req, project_id, target.sa_id, target.parsed);
        if let Err(e) = crate::gdrive::sign_service_account_jwt(&acc, Utc::now().timestamp()) {
            let msg = format!(
                "验证 SA '{}' JWT 私钥失败: {}",
                target.sa_email,
                sanitize_error_for_log(&e.to_string())
            );
            self.emit_log("WARN", "AutoSA", msg.clone());
            report.errors.push(msg);
            self.rollback_unpersisted_sa(
                gcp_acc,
                project_id,
                target.sa_email,
                "验证 JWT 私钥失败",
                report,
            )
            .await;
            return PersistSaOutcome::ValidationFailed;
        }
        if let Err(e) = self.db.upsert_account(&acc).await {
            let msg = format!(
                "写入本地 SA '{}' 失败: {}",
                target.sa_email,
                sanitize_error_for_log(&e.to_string())
            );
            self.emit_log("WARN", "AutoSA", msg.clone());
            report.errors.push(msg.clone());
            report.steps.push(SaProvisionStepLog {
                stage: "sa_persist".into(),
                ok: false,
                message: msg,
            });
            self.rollback_unpersisted_sas(
                gcp_acc,
                project_id,
                target.remaining_pending,
                "写入本地数据库失败",
                report,
            )
            .await;
            return PersistSaOutcome::DbWriteFailed;
        }
        self.gdrive.invalidate_account_cache(&acc.id);
        created_ids.push(acc.id.clone());
        report.created_sa_emails.push(acc.email.clone());
        report.created_sa_count += 1;
        self.update_job_progress(
            ctx.job_id,
            format!(
                "已签发并落库 SA ({}/{})",
                report.created_sa_count, total_planned
            ),
            report.created_sa_count,
            Some(total_planned),
        );
        PersistSaOutcome::Persisted
    }
}
