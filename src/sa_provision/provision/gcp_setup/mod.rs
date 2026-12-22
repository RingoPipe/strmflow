mod key_issuance;
mod pool;
mod project_apis;
mod sa_creation;

use self::key_issuance::ChunkKeyOutcome;
use super::ProvisionJobCtx;
use crate::models::{GoogleAccount, SaProvisionRunReport, SaProvisionRunReq};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;

const SA_PIPELINE_BATCH_SIZE: usize = 8;

#[derive(Clone, Copy)]
struct SaCreationBatchCtx<'a> {
    gcp_acc: &'a GoogleAccount,
    project_id: &'a str,
    total_planned: usize,
    ctx: &'a ProvisionJobCtx<'a>,
}

impl SaProvisionService {
    pub(super) async fn provision_phase_a_generate_sas(
        &self,
        req: &SaProvisionRunReq,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<(Vec<String>, bool)> {
        let gcp_acc = self
            .db
            .get_account(req.gcp_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("请选择用于创建 SA 的 GCP OAuth 账号"))?;
        if gcp_acc.is_service_account() {
            bail!("GCP 建号账号必须是人类 OAuth 账号");
        }
        let sa_count = req.sa_count.clamp(1, 100);

        let project_id = self
            .resolve_or_create_gcp_project(req, &gcp_acc, sa_count, ctx, report)
            .await?;
        report.project_id = project_id.clone();

        self.ensure_gcp_project_apis(&gcp_acc, &project_id, sa_count, ctx, report)
            .await;
        if report.cancelled {
            return Ok((Vec::new(), false));
        }

        self.update_job_progress(
            ctx.job_id,
            format!("扫描项目 {} 现有 SA 避免重名...", project_id),
            0,
            Some(sa_count),
        );
        let existing_sas = self
            .gdrive
            .admin()
            .list_project_service_accounts(&gcp_acc, &project_id)
            .await
            .unwrap_or_default();
        let existing_set: HashSet<String> = existing_sas.into_iter().collect();
        let prefix = if req.sa_name_prefix.trim().is_empty() {
            "sf-sa"
        } else {
            req.sa_name_prefix.trim()
        };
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

        let batch = SaCreationBatchCtx {
            gcp_acc: &gcp_acc,
            project_id: &project_id,
            total_planned: planned_ids.len(),
            ctx,
        };
        let mut created_ids: Vec<String> = Vec::new();
        let mut db_write_failed = false;
        let mut sa_created_cursor = 0usize;
        let mut key_cursor = 0usize;
        for chunk in planned_ids.chunks(SA_PIPELINE_BATCH_SIZE) {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            let pending_keys = self
                .create_sa_chunk(&batch, chunk, &mut sa_created_cursor, report)
                .await;
            if report.cancelled {
                if !pending_keys.is_empty() {
                    self.rollback_unpersisted_sas(
                        &gcp_acc,
                        &project_id,
                        &pending_keys,
                        "任务已取消",
                        report,
                    )
                    .await;
                }
                break;
            }
            if pending_keys.is_empty() {
                continue;
            }

            // Ensure minimum IAM propagation headroom even for small tail batches.
            let cancelled = if pending_keys.len() <= 3 {
                gentle_throttle_sleep(1800, 300, Some(ctx.ctrl)).await
            } else {
                gentle_throttle_sleep(750, 250, Some(ctx.ctrl)).await
            };
            if cancelled {
                report.cancelled = true;
                self.rollback_unpersisted_sas(
                    &gcp_acc,
                    &project_id,
                    &pending_keys,
                    "任务已取消",
                    report,
                )
                .await;
                break;
            }

            let chunk_outcome = self
                .issue_sa_keys_for_chunk(
                    req,
                    &batch,
                    pending_keys,
                    &mut key_cursor,
                    &mut created_ids,
                    report,
                )
                .await;
            if chunk_outcome == ChunkKeyOutcome::DbWriteFailed {
                db_write_failed = true;
                break;
            }
            if report.cancelled {
                break;
            }
        }

        if !created_ids.is_empty() {
            self.attach_created_sas_to_pool(req, &project_id, &created_ids, report)
                .await?;
        }

        Ok((created_ids, db_write_failed))
    }
}
