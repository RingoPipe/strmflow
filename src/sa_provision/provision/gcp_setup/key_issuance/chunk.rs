use super::super::SaCreationBatchCtx;
use super::persist::{PendingSaPersist, PersistSaOutcome};
use super::ChunkKeyOutcome;
use crate::models::{SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog};
use crate::sa_provision::helpers::{gentle_throttle_sleep, sanitize_error_for_log};
use crate::sa_provision::SaProvisionService;

pub(in super::super) struct KeyIssuanceState<'a> {
    pub(in super::super) key_cursor: &'a mut usize,
    pub(in super::super) created_ids: &'a mut Vec<String>,
}

enum SingleKeyOutcome {
    Continue,
    Cancelled,
    DbWriteFailed,
}

impl SaProvisionService {
    pub(in super::super) async fn issue_sa_keys_for_chunk(
        &self,
        req: &SaProvisionRunReq,
        batch: &SaCreationBatchCtx<'_>,
        pending_keys: Vec<(String, String)>,
        state: &mut KeyIssuanceState<'_>,
        report: &mut SaProvisionRunReport,
    ) -> ChunkKeyOutcome {
        // Issue keys for the chunk with up to 5 exponential-backoff retries
        // on transient IAM 404 propagation / 429 / 5xx errors (~22s coverage).
        for (idx, (sa_id, _sa_email)) in pending_keys.iter().enumerate() {
            if batch.ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                self.rollback_unpersisted_sas(
                    batch.gcp_acc,
                    batch.project_id,
                    &pending_keys[idx..],
                    "任务已取消",
                    report,
                )
                .await;
                break;
            }
            *state.key_cursor += 1;
            self.update_job_progress(
                batch.ctx.job_id,
                format!(
                    "阶段 2/2 签发私钥 ({}/{})：{}",
                    *state.key_cursor, batch.total_planned, sa_id
                ),
                report.created_sa_count,
                Some(batch.total_planned),
            );

            match self
                .issue_and_persist_single_sa_key(
                    req,
                    batch,
                    &pending_keys[idx..],
                    state.created_ids,
                    report,
                )
                .await
            {
                SingleKeyOutcome::Continue => {}
                SingleKeyOutcome::Cancelled => break,
                SingleKeyOutcome::DbWriteFailed => return ChunkKeyOutcome::DbWriteFailed,
            }

            if gentle_throttle_sleep(350, 150, Some(batch.ctx.ctrl)).await {
                report.cancelled = true;
                if idx + 1 < pending_keys.len() {
                    self.rollback_unpersisted_sas(
                        batch.gcp_acc,
                        batch.project_id,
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

    async fn issue_and_persist_single_sa_key(
        &self,
        req: &SaProvisionRunReq,
        batch: &SaCreationBatchCtx<'_>,
        remaining_pending: &[(String, String)],
        created_ids: &mut Vec<String>,
        report: &mut SaProvisionRunReport,
    ) -> SingleKeyOutcome {
        let (sa_id, sa_email) = &remaining_pending[0];
        let key_res = self
            .create_sa_key_with_retries(batch, sa_id, sa_email, report)
            .await;
        if report.cancelled {
            self.rollback_unpersisted_sas(
                batch.gcp_acc,
                batch.project_id,
                remaining_pending,
                "任务已取消",
                report,
            )
            .await;
            return SingleKeyOutcome::Cancelled;
        }

        let parsed = match key_res {
            Ok(p) => p,
            Err(e) => {
                let msg = format!(
                    "签发 SA 私钥 '{}' 失败: {}",
                    sa_email,
                    sanitize_error_for_log(&e.to_string())
                );
                self.emit_log("WARN", "AutoSA", msg.clone());
                report.errors.push(msg.clone());
                report.steps.push(SaProvisionStepLog {
                    stage: "sa_key".into(),
                    ok: false,
                    message: msg,
                });
                self.rollback_unpersisted_sa(
                    batch.gcp_acc,
                    batch.project_id,
                    sa_email,
                    "签发私钥失败",
                    report,
                )
                .await;
                return SingleKeyOutcome::Continue;
            }
        };

        let persist_outcome = self
            .validate_and_persist_sa_key(
                PendingSaPersist {
                    req,
                    batch,
                    sa_id,
                    sa_email,
                    remaining_pending,
                    parsed: &parsed,
                },
                created_ids,
                report,
            )
            .await;
        match persist_outcome {
            PersistSaOutcome::Persisted | PersistSaOutcome::ValidationFailed => {
                SingleKeyOutcome::Continue
            }
            PersistSaOutcome::DbWriteFailed => SingleKeyOutcome::DbWriteFailed,
        }
    }
}
