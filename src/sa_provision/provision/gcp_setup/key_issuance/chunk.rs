use super::super::SaCreationBatchCtx;
use super::persist::{PendingSaPersist, PersistSaOutcome};
use super::ChunkKeyOutcome;
use crate::models::{SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;

impl SaProvisionService {
    pub(in super::super) async fn issue_sa_keys_for_chunk(
        &self,
        req: &SaProvisionRunReq,
        batch: &SaCreationBatchCtx<'_>,
        pending_keys: Vec<(String, String)>,
        key_cursor: &mut usize,
        created_ids: &mut Vec<String>,
        report: &mut SaProvisionRunReport,
    ) -> ChunkKeyOutcome {
        let SaCreationBatchCtx {
            gcp_acc,
            project_id,
            total_planned,
            ctx,
        } = *batch;
        // Issue keys for the chunk with up to 5 exponential-backoff retries
        // on transient IAM 404 propagation / 429 / 5xx errors (~22s coverage).
        for (idx, (sa_id, sa_email)) in pending_keys.iter().enumerate() {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                self.rollback_unpersisted_sas(
                    gcp_acc,
                    project_id,
                    &pending_keys[idx..],
                    "任务已取消",
                    report,
                )
                .await;
                break;
            }
            *key_cursor += 1;
            self.update_job_progress(
                ctx.job_id,
                format!(
                    "阶段 2/2 签发私钥 ({}/{})：{}",
                    *key_cursor, total_planned, sa_id
                ),
                report.created_sa_count,
                Some(total_planned),
            );

            let key_res = self
                .create_sa_key_with_retries(gcp_acc, project_id, sa_id, sa_email, ctx, report)
                .await;
            if report.cancelled {
                self.rollback_unpersisted_sas(
                    gcp_acc,
                    project_id,
                    &pending_keys[idx..],
                    "任务已取消",
                    report,
                )
                .await;
                break;
            }

            let parsed = match key_res {
                Ok(p) => p,
                Err(e) => {
                    let msg = format!("签发 SA 私钥 '{}' 失败: {}", sa_email, e);
                    self.emit_log("WARN", "AutoSA", msg.clone());
                    report.errors.push(msg.clone());
                    report.steps.push(SaProvisionStepLog {
                        stage: "sa_key".into(),
                        ok: false,
                        message: msg,
                    });
                    self.rollback_unpersisted_sa(
                        gcp_acc,
                        project_id,
                        sa_email,
                        "签发私钥失败",
                        report,
                    )
                    .await;
                    continue;
                }
            };

            let persist_outcome = self
                .validate_and_persist_sa_key(
                    PendingSaPersist {
                        req,
                        batch,
                        sa_id,
                        sa_email,
                        remaining_pending: &pending_keys[idx..],
                        parsed: &parsed,
                    },
                    created_ids,
                    report,
                )
                .await;
            match persist_outcome {
                PersistSaOutcome::Persisted => {}
                PersistSaOutcome::ValidationFailed => continue,
                PersistSaOutcome::DbWriteFailed => return ChunkKeyOutcome::DbWriteFailed,
            }

            if gentle_throttle_sleep(350, 150, Some(ctx.ctrl)).await {
                report.cancelled = true;
                if idx + 1 < pending_keys.len() {
                    self.rollback_unpersisted_sas(
                        gcp_acc,
                        project_id,
                        &pending_keys[idx + 1..],
                        "任务已取消",
                        report,
                    )
                    .await;
                }
                break;
            }
        }
        ChunkKeyOutcome::Completed
    }
}
