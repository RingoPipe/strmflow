use super::ProvisionJobCtx;
use crate::gdrive::ParsedServiceAccountJson;
use crate::models::{
    AccountPool, GoogleAccount, GoogleAuthType, PoolScheduleStrategy, SaProvisionRunReport,
    SaProvisionRunReq, SaProvisionStepLog,
};
use crate::sa_provision::helpers::{gentle_throttle_sleep, is_retryable_sa_key_error};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use std::collections::HashSet;
use uuid::Uuid;

const SA_PIPELINE_BATCH_SIZE: usize = 8;
const SA_KEY_RETRY_DELAYS_MS: &[u64] = &[1500, 2500, 4000, 6000, 8000];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChunkKeyOutcome {
    Completed,
    DbWriteFailed,
}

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

    async fn resolve_or_create_gcp_project(
        &self,
        req: &SaProvisionRunReq,
        gcp_acc: &GoogleAccount,
        sa_count: usize,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<String> {
        if !req.create_new_project {
            let pid = req.project_id.trim().to_string();
            if pid.is_empty() {
                bail!("请选择已有 GCP 项目或勾选「新建 GCP 项目」");
            }
            return Ok(pid);
        }

        let raw_name = if req.new_project_name.trim().is_empty() {
            "StrmFlow SA Pool".to_string()
        } else {
            req.new_project_name.trim().to_string()
        };
        let pid = if !req.project_id.trim().is_empty() {
            req.project_id.trim().to_lowercase()
        } else {
            let prefix = crate::gdrive::sanitize_sa_prefix(&raw_name);
            let suffix = &Uuid::new_v4().simple().to_string()[..6];
            let mut cand = format!("{}-{}", prefix, suffix);
            if cand.len() > 30 {
                cand.truncate(30);
                cand = cand.trim_end_matches('-').to_string();
            }
            cand
        };

        self.update_job_progress(
            ctx.job_id,
            format!("正在创建 GCP 项目 {}...", pid),
            0,
            Some(sa_count),
        );
        self.gdrive
            .admin()
            .create_gcp_project(gcp_acc, &pid, &raw_name)
            .await?;
        report.steps.push(SaProvisionStepLog {
            stage: "gcp_project".into(),
            ok: true,
            message: format!("已创建并激活 GCP 项目 {}", pid),
        });
        Ok(pid)
    }

    async fn ensure_gcp_project_apis(
        &self,
        gcp_acc: &GoogleAccount,
        project_id: &str,
        sa_count: usize,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) {
        for (svc, label) in [
            ("iam.googleapis.com", "IAM API"),
            ("drive.googleapis.com", "Google Drive API"),
        ] {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            self.update_job_progress(
                ctx.job_id,
                format!("检查并启用 {}...", label),
                0,
                Some(sa_count),
            );
            let enabled = self
                .gdrive
                .admin()
                .is_gcp_service_enabled(gcp_acc, project_id, svc)
                .await
                .unwrap_or(false);
            if enabled {
                continue;
            }
            match self
                .gdrive
                .admin()
                .enable_gcp_service(gcp_acc, project_id, svc)
                .await
            {
                Ok(()) => report.steps.push(SaProvisionStepLog {
                    stage: "gcp_api".into(),
                    ok: true,
                    message: format!("已在项目 {} 启用 {}", project_id, label),
                }),
                Err(e) => {
                    report.errors.push(format!("启用 {} 失败: {}", label, e));
                    report.steps.push(SaProvisionStepLog {
                        stage: "gcp_api".into(),
                        ok: false,
                        message: format!("启用 {} 失败: {}", label, e),
                    });
                }
            }
        }
    }

    async fn create_sa_chunk(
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
                    let msg = format!("创建 SA '{}' 失败: {}", sa_id, e);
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

    async fn issue_sa_keys_for_chunk(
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

            let acc = Self::build_provisioned_sa_account(req, project_id, sa_id, &parsed);
            if let Err(e) = crate::gdrive::sign_service_account_jwt(&acc, Utc::now().timestamp()) {
                let msg = format!("验证 SA '{}' JWT 私钥失败: {}", sa_email, e);
                self.emit_log("WARN", "AutoSA", msg.clone());
                report.errors.push(msg);
                self.rollback_unpersisted_sa(
                    gcp_acc,
                    project_id,
                    sa_email,
                    "验证 JWT 私钥失败",
                    report,
                )
                .await;
                continue;
            }
            if let Err(e) = self.db.upsert_account(&acc).await {
                let msg = format!("写入本地 SA '{}' 失败: {}", sa_email, e);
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
                    &pending_keys[idx..],
                    "写入本地数据库失败",
                    report,
                )
                .await;
                return ChunkKeyOutcome::DbWriteFailed;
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

    async fn rollback_unpersisted_sas(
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

    async fn rollback_unpersisted_sa(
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
                    sa_email, reason, e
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

    async fn create_sa_key_with_retries(
        &self,
        gcp_acc: &GoogleAccount,
        project_id: &str,
        sa_id: &str,
        sa_email: &str,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<ParsedServiceAccountJson> {
        let mut key_res = self
            .gdrive
            .admin()
            .create_service_account_key(gcp_acc, project_id, sa_email)
            .await;
        let Err(ref first_err) = key_res else {
            return key_res;
        };
        if !is_retryable_sa_key_error(&first_err.to_string()) {
            return key_res;
        }

        for (retry_idx, &delay_ms) in SA_KEY_RETRY_DELAYS_MS.iter().enumerate() {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            self.emit_log(
                "INFO",
                "AutoSA",
                format!(
                    "SA '{}' IAM 尚未全局同步或遇临时错误，{}ms 后执行第 {}/{} 次重试签发私钥...",
                    sa_id,
                    delay_ms,
                    retry_idx + 1,
                    SA_KEY_RETRY_DELAYS_MS.len()
                ),
            );
            if gentle_throttle_sleep(delay_ms, 300, Some(ctx.ctrl)).await {
                report.cancelled = true;
                break;
            }
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            match self
                .gdrive
                .admin()
                .create_service_account_key(gcp_acc, project_id, sa_email)
                .await
            {
                Ok(k) => {
                    key_res = Ok(k);
                    break;
                }
                Err(next_err) => {
                    let retryable = is_retryable_sa_key_error(&next_err.to_string());
                    key_res = Err(next_err);
                    if !retryable {
                        break;
                    }
                }
            }
        }
        key_res
    }

    fn build_provisioned_sa_account(
        req: &SaProvisionRunReq,
        project_id: &str,
        sa_id: &str,
        parsed: &ParsedServiceAccountJson,
    ) -> GoogleAccount {
        GoogleAccount {
            id: format!("sa-{}", Uuid::new_v4().simple()),
            name: format!("SA · {} ({})", sa_id, project_id),
            email: parsed.client_email.trim().to_string(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: parsed.client_id.trim().to_string(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: parsed.private_key.trim().to_string(),
            sa_project_id: if parsed.project_id.trim().is_empty() {
                project_id.to_string()
            } else {
                parsed.project_id.trim().to_string()
            },
            sa_token_uri: parsed.token_uri.trim().to_string(),
            oauth_scopes: String::new(),
            qps_limit: req.qps_limit.filter(|q| *q > 0.0),
            enabled: true,
            read_only_lock: req.read_only_lock,
            created_at: Utc::now(),
        }
    }

    async fn attach_created_sas_to_pool(
        &self,
        req: &SaProvisionRunReq,
        project_id: &str,
        created_ids: &[String],
        report: &mut SaProvisionRunReport,
    ) -> Result<()> {
        if !req.pool_id.trim().is_empty() {
            let Some(mut pool) = self.db.get_pool(req.pool_id.trim()).await? else {
                return Ok(());
            };
            for cid in created_ids {
                if !pool.account_ids.contains(cid) {
                    pool.account_ids.push(cid.clone());
                }
            }
            self.db.upsert_pool(&pool).await?;
            report.pool_id = pool.id.clone();
            report.steps.push(SaProvisionStepLog {
                stage: "pool".into(),
                ok: true,
                message: format!(
                    "已将 {} 个新 SA 并入号池「{}」",
                    created_ids.len(),
                    pool.name
                ),
            });
            return Ok(());
        }

        let pool_name = if req.new_pool_name.trim().is_empty() {
            format!("自动SA池 · {}", project_id)
        } else {
            req.new_pool_name.trim().to_string()
        };
        let pool = AccountPool {
            id: format!("pool-{}", Uuid::new_v4().simple()),
            name: pool_name.clone(),
            description: format!(
                "由全自动 SA 向导在项目 {} 创建（{} 个 SA）",
                project_id,
                created_ids.len()
            ),
            account_ids: created_ids.to_vec(),
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 0,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        self.db.upsert_pool(&pool).await?;
        report.pool_id = pool.id.clone();
        report.steps.push(SaProvisionStepLog {
            stage: "pool".into(),
            ok: true,
            message: format!(
                "已新建号池「{}」并纳入 {} 个 SA",
                pool_name,
                created_ids.len()
            ),
        });
        Ok(())
    }
}
