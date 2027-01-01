mod key_issuance;
mod pool;
mod project_apis;
mod sa_creation;

use self::key_issuance::{ChunkKeyOutcome, KeyIssuanceState};
use super::ProvisionJobCtx;
use crate::models::{GoogleAccount, SaProvisionRunReport, SaProvisionRunReq};
use crate::sa_provision::helpers::{
    gentle_throttle_sleep, sanitize_error_for_log, validate_sa_name_prefix,
};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::collections::HashSet;

const SA_PIPELINE_BATCH_SIZE: usize = 8;

#[derive(Clone, Copy)]
struct SaCreationBatchCtx<'a> {
    gcp_acc: &'a GoogleAccount,
    project_id: &'a str,
    total_planned: usize,
    ctx: &'a ProvisionJobCtx<'a>,
}

struct SaBatchProgress {
    sa_created_cursor: usize,
    key_cursor: usize,
    created_ids: Vec<String>,
}

impl SaProvisionService {
    pub(super) async fn provision_phase_a_generate_sas(
        &self,
        req: &SaProvisionRunReq,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<(Vec<String>, bool)> {
        let gcp_acc = self
            .resolve_oauth_admin_account(
                &req.gcp_account_id,
                false,
                "请选择用于创建 SA 的 GCP OAuth 账号",
                "GCP 建号账号必须是人类 OAuth 账号",
            )
            .await?;
        let sa_count = req.sa_count.clamp(1, 100);
        let sa_prefix = validate_sa_name_prefix(&req.sa_name_prefix)?;

        if ctx.ctrl.wait_if_paused_or_cancelled().await {
            report.cancelled = true;
            return Ok((Vec::new(), false));
        }

        let project_id = self
            .resolve_or_create_gcp_project(req, &gcp_acc, sa_count, ctx, report)
            .await?;
        report.project_id = project_id.clone();

        self.ensure_gcp_project_apis(&gcp_acc, &project_id, sa_count, ctx, report)
            .await;
        if report.cancelled {
            return Ok((Vec::new(), false));
        }

        if ctx.ctrl.wait_if_paused_or_cancelled().await {
            report.cancelled = true;
            return Ok((Vec::new(), false));
        }

        let planned_ids = self
            .plan_project_sa_ids(sa_prefix, &gcp_acc, &project_id, sa_count, ctx)
            .await;
        if ctx.ctrl.wait_if_paused_or_cancelled().await {
            report.cancelled = true;
            return Ok((Vec::new(), false));
        }

        let batch = SaCreationBatchCtx {
            gcp_acc: &gcp_acc,
            project_id: &project_id,
            total_planned: planned_ids.len(),
            ctx,
        };
        let mut progress = SaBatchProgress {
            sa_created_cursor: 0,
            key_cursor: 0,
            created_ids: Vec::new(),
        };
        let mut db_write_failed = false;

        for chunk in planned_ids.chunks(SA_PIPELINE_BATCH_SIZE) {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            if self
                .process_sa_creation_chunk(req, &batch, chunk, &mut progress, report)
                .await
                == ChunkKeyOutcome::DbWriteFailed
            {
                db_write_failed = true;
                break;
            }
            if report.cancelled {
                break;
            }
        }

        if !progress.created_ids.is_empty() {
            self.attach_created_sas_to_pool(req, &project_id, &progress.created_ids, report)
                .await?;
        }

        Ok((progress.created_ids, db_write_failed))
    }

    async fn plan_project_sa_ids(
        &self,
        prefix: &str,
        gcp_acc: &GoogleAccount,
        project_id: &str,
        sa_count: usize,
        ctx: &ProvisionJobCtx<'_>,
    ) -> Vec<String> {
        self.update_job_progress(
            ctx.job_id,
            format!("扫描项目 {} 现有 SA 避免重名...", project_id),
            0,
            Some(sa_count),
        );
        let existing_sas = match self
            .gdrive
            .admin()
            .list_project_service_accounts(gcp_acc, project_id)
            .await
        {
            Ok(list) => list,
            Err(err) => {
                tracing::warn!(
                    project_id = %project_id,
                    error = %sanitize_error_for_log(&format!("{:#}", err)),
                    "Failed to list existing project service accounts before planning SA IDs"
                );
                Vec::new()
            }
        };
        let existing_set: HashSet<String> = existing_sas.into_iter().collect();
        let planned_ids = crate::gdrive::plan_next_sa_ids(prefix, sa_count, &existing_set);

        self.emit_log(
            "INFO",
            "AutoSA",
            format!(
                "开始在项目 {} 分批两阶段签发 {} 个 Service Account（每批 {} 个，当前项目已有 {} 个）",
                project_id,
                planned_ids.len(),
                SA_PIPELINE_BATCH_SIZE,
                existing_set.len()
            ),
        );
        planned_ids
    }

    async fn process_sa_creation_chunk(
        &self,
        req: &SaProvisionRunReq,
        batch: &SaCreationBatchCtx<'_>,
        chunk: &[String],
        progress: &mut SaBatchProgress,
        report: &mut SaProvisionRunReport,
    ) -> ChunkKeyOutcome {
        let pending_keys = self
            .create_sa_chunk(batch, chunk, &mut progress.sa_created_cursor, report)
            .await;
        if report.cancelled {
            if !pending_keys.is_empty() {
                self.rollback_unpersisted_sas(
                    batch.gcp_acc,
                    batch.project_id,
                    &pending_keys,
                    "任务已取消",
                    report,
                )
                .await;
            }
            return ChunkKeyOutcome::Completed;
        }
        if pending_keys.is_empty() {
            return ChunkKeyOutcome::Completed;
        }

        // Ensure minimum IAM propagation headroom even for small tail batches.
        let cancelled = if pending_keys.len() <= 3 {
            gentle_throttle_sleep(1800, 300, Some(batch.ctx.ctrl)).await
        } else {
            gentle_throttle_sleep(750, 250, Some(batch.ctx.ctrl)).await
        };
        if cancelled {
            report.cancelled = true;
            self.rollback_unpersisted_sas(
                batch.gcp_acc,
                batch.project_id,
                &pending_keys,
                "任务已取消",
                report,
            )
            .await;
            return ChunkKeyOutcome::Completed;
        }

        let mut key_state = KeyIssuanceState {
            key_cursor: &mut progress.key_cursor,
            created_ids: &mut progress.created_ids,
        };
        self.issue_sa_keys_for_chunk(req, batch, pending_keys, &mut key_state, report)
            .await
    }
}
