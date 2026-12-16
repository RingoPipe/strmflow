use crate::gdrive::{GoogleDriveHub, ParsedServiceAccountJson};
use crate::job_control::JobControl;
use crate::models::{
    AccountPool, DrivePermissionBrief, DriveRecord, GoogleAccount, GoogleAuthType,
    PoolScheduleStrategy, SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog,
};
use crate::sa_provision::helpers::{
    gentle_throttle_sleep, is_retryable_sa_key_error, normalize_drive_perm_role,
};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use uuid::Uuid;

const SA_PIPELINE_BATCH_SIZE: usize = 8;
const SA_KEY_RETRY_DELAYS_MS: &[u64] = &[1500, 2500, 4000, 6000, 8000];

pub(crate) fn resolve_provision_auth_mode(req: &SaProvisionRunReq) -> Result<String> {
    match req.auth_mode.trim().to_ascii_lowercase().as_str() {
        "generate_only" | "org_group" | "free_group" | "direct_sa" => {
            Ok(req.auth_mode.trim().to_ascii_lowercase())
        }
        "" => {
            if !req.drive_ids.is_empty() {
                Ok("direct_sa".to_string())
            } else {
                Ok("generate_only".to_string())
            }
        }
        other => bail!("不支持的授权模式: {}", other),
    }
}

struct ProvisionJobCtx<'a> {
    job_id: &'a str,
    ctrl: &'a JobControl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChunkKeyOutcome {
    Completed,
    DbWriteFailed,
}

impl SaProvisionService {
    /// Executes the 3-mode Auto SA Provisioner pipeline with gentle anti-abuse throttling,
    /// ActiveJob pause/cancel controls, 600-member Shared Drive safety guard, and automatic post-grant role probe.
    pub async fn run_sa_provision(&self, req: &SaProvisionRunReq) -> Result<SaProvisionRunReport> {
        let t0 = Instant::now();
        let auth_mode = resolve_provision_auth_mode(req)?;
        let norm_role = normalize_drive_perm_role(&req.drive_role);
        if GoogleDriveHub::is_free_google_group_email(req.group_email.trim()) {
            let _ = self.record_free_group_history(req.group_email.trim()).await;
        }

        if self.has_active_job("sa_provision", "global") {
            bail!("当前已有 SA 自动签发/授权任务正在运行，请等待其完成或先停止后再试");
        }

        let action_label = match auth_mode.as_str() {
            "org_group" => "SA 签发 + 域名群组全自动授权",
            "free_group" => "SA 签发 + 免费群组授权",
            "direct_sa" => "SA 签发 + 共享盘直加授权",
            _ => "GCP SA 自动批量签发",
        };
        let job_guard = self.begin_job(
            "sa_provision",
            "global",
            "全自动 SA 签发器",
            action_label,
            "初始化任务参数...",
        );
        let job_id = job_guard.id().to_string();
        let ctrl = job_guard.control();
        let ctx = ProvisionJobCtx {
            job_id: &job_id,
            ctrl: &ctrl,
        };

        let mut report = SaProvisionRunReport {
            project_id: req.project_id.trim().to_string(),
            pool_id: req.pool_id.trim().to_string(),
            auth_mode: auth_mode.clone(),
            group_email: req.group_email.trim().to_string(),
            ..Default::default()
        };

        // Phase A: Optional GCP SA Generation
        let (created_ids, phase_a_db_failed) = if req.generate_sas {
            self.provision_phase_a_generate_sas(req, &ctx, &mut report)
                .await?
        } else {
            (Vec::new(), false)
        };

        let abort_after_phase_a = report.cancelled || phase_a_db_failed;

        // Resolve Target SAs & Target Drives for Authorization
        let target_accounts = if abort_after_phase_a {
            Vec::new()
        } else {
            self.resolve_provision_target_sas(req, &created_ids, &mut report)
                .await?
        };
        let target_drives: Vec<DriveRecord> = if abort_after_phase_a {
            Vec::new()
        } else {
            let all_drives = self.db.list_drives().await?;
            req.drive_ids
                .iter()
                .filter_map(|did| {
                    all_drives
                        .iter()
                        .find(|d| d.drive_id == did.trim())
                        .cloned()
                })
                .collect()
        };

        // Phase B: 3-Mode Shared Drive Authorization
        let granted_any_drive = if abort_after_phase_a {
            false
        } else {
            self.provision_phase_b_authorize(
                req,
                &auth_mode,
                norm_role,
                &target_drives,
                &ctx,
                &mut report,
            )
            .await?
        };

        // Phase C: Auto-Refresh Real Drive Role Cache
        if granted_any_drive
            && !abort_after_phase_a
            && !target_accounts.is_empty()
            && !target_drives.is_empty()
        {
            self.provision_phase_c_refresh_roles(
                &target_drives,
                &target_accounts,
                &ctx,
                &mut report,
            )
            .await?;
        }

        report.duration_ms = t0.elapsed().as_millis();
        self.emit_log(
            if report.errors.is_empty() {
                "SUCCESS"
            } else {
                "WARN"
            },
            "AutoSA",
            format!(
                "全自动 SA 任务结束 ({})：新签发 {} SA，群组 +{}，网盘授权 +{} / 更新 {} / 跳过 {}，错误 {} 条，耗时 {:.1}s",
                report.auth_mode,
                report.created_sa_count,
                report.group_members_added,
                report.drive_perms_created,
                report.drive_perms_updated,
                report.drive_perms_skipped,
                report.errors.len(),
                report.duration_ms as f64 / 1000.0
            ),
        );
        Ok(report)
    }

    // Phase A: GCP SA generation

    async fn provision_phase_a_generate_sas(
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
            .list_project_service_accounts(&gcp_acc, &project_id)
            .await
            .unwrap_or_default();
        let existing_set: HashSet<String> = existing_sas.into_iter().collect();
        let prefix = if req.sa_name_prefix.trim().is_empty() {
            "sf-sa"
        } else {
            req.sa_name_prefix.trim()
        };
        let planned_ids = GoogleDriveHub::plan_next_sa_ids(prefix, sa_count, &existing_set);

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
                .create_sa_chunk(
                    &gcp_acc,
                    &project_id,
                    chunk,
                    planned_ids.len(),
                    &mut sa_created_cursor,
                    ctx,
                    report,
                )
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
            if pending_keys.len() <= 3 {
                gentle_throttle_sleep(1800, 300).await;
            } else {
                gentle_throttle_sleep(750, 250).await;
            }

            let chunk_outcome = self
                .issue_sa_keys_for_chunk(
                    req,
                    &gcp_acc,
                    &project_id,
                    pending_keys,
                    planned_ids.len(),
                    &mut key_cursor,
                    &mut created_ids,
                    ctx,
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
            let prefix = GoogleDriveHub::sanitize_sa_prefix(&raw_name);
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
                .is_gcp_service_enabled(gcp_acc, project_id, svc)
                .await
                .unwrap_or(false);
            if enabled {
                continue;
            }
            match self
                .gdrive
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

    #[allow(clippy::too_many_arguments)]
    async fn create_sa_chunk(
        &self,
        gcp_acc: &GoogleAccount,
        project_id: &str,
        chunk: &[String],
        total_planned: usize,
        sa_created_cursor: &mut usize,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Vec<(String, String)> {
        // Stage 1: Create all Service Accounts in this chunk first so Google IAM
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
                .create_service_account(gcp_acc, project_id, sa_id, sa_id)
                .await
            {
                Ok(em) => {
                    pending_keys.push((sa_id.clone(), em));
                    gentle_throttle_sleep(450, 200).await;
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
                    gentle_throttle_sleep(1200, 300).await;
                }
            }
        }
        pending_keys
    }

    #[allow(clippy::too_many_arguments)]
    async fn issue_sa_keys_for_chunk(
        &self,
        req: &SaProvisionRunReq,
        gcp_acc: &GoogleAccount,
        project_id: &str,
        pending_keys: Vec<(String, String)>,
        total_planned: usize,
        key_cursor: &mut usize,
        created_ids: &mut Vec<String>,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> ChunkKeyOutcome {
        // Stage 2: Issue keys for the chunk with up to 5 exponential-backoff retries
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
            if let Err(e) = GoogleDriveHub::sign_service_account_jwt(&acc, Utc::now().timestamp()) {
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
            gentle_throttle_sleep(350, 150).await;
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
            gentle_throttle_sleep(delay_ms, 300).await;
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            match self
                .gdrive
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

    // Target SA resolution

    async fn resolve_provision_target_sas(
        &self,
        req: &SaProvisionRunReq,
        created_ids: &[String],
        report: &mut SaProvisionRunReport,
    ) -> Result<Vec<GoogleAccount>> {
        let mut target_account_ids: Vec<String> = Vec::new();
        if !created_ids.is_empty() {
            target_account_ids.extend(created_ids.iter().cloned());
        } else {
            if !req.pool_id.trim().is_empty() {
                if let Some(pool) = self.db.get_pool(req.pool_id.trim()).await? {
                    report.pool_id = pool.id.clone();
                    target_account_ids.extend(pool.account_ids);
                }
            }
            for aid in &req.account_ids {
                let t = aid.trim();
                if !t.is_empty() && !target_account_ids.iter().any(|x| x == t) {
                    target_account_ids.push(t.to_string());
                }
            }
        }

        let (target_accounts, target_emails) = self
            .db
            .run_blocking(move |db| {
                let mut target_accounts: Vec<GoogleAccount> = Vec::new();
                let mut target_emails: Vec<String> = Vec::new();
                let mut seen_emails = HashSet::new();
                for aid in &target_account_ids {
                    let Some(acc) = db.get_account(aid)? else {
                        continue;
                    };
                    if !acc.is_service_account() || acc.email.trim().is_empty() {
                        continue;
                    }
                    let low = acc.email.trim().to_lowercase();
                    if seen_emails.insert(low) {
                        target_emails.push(acc.email.trim().to_string());
                        target_accounts.push(acc);
                    }
                }
                Ok((target_accounts, target_emails))
            })
            .await?;
        report.target_sa_emails.extend(target_emails);
        Ok(target_accounts)
    }

    // Phase B: 3-mode Shared Drive authorization

    async fn provision_phase_b_authorize(
        &self,
        req: &SaProvisionRunReq,
        auth_mode: &str,
        norm_role: &str,
        target_drives: &[DriveRecord],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        match auth_mode {
            "generate_only" => {
                report.steps.push(SaProvisionStepLog {
                    stage: "auth".into(),
                    ok: true,
                    message: format!(
                        "仅建号模式完成：当前共就绪 {} 个 SA 邮箱",
                        report.target_sa_emails.len()
                    ),
                });
                Ok(false)
            }
            "free_group" => {
                self.provision_phase_b_free_group(req, norm_role, target_drives, ctx, report)
                    .await
            }
            "org_group" => {
                self.provision_phase_b_org_group(req, norm_role, target_drives, ctx, report)
                    .await
            }
            "direct_sa" => {
                self.provision_phase_b_direct_sa(req, norm_role, target_drives, ctx, report)
                    .await
            }
            _ => Ok(false),
        }
    }

    async fn provision_phase_b_free_group(
        &self,
        req: &SaProvisionRunReq,
        norm_role: &str,
        target_drives: &[DriveRecord],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        let ge = req.group_email.trim();
        report.steps.push(SaProvisionStepLog {
            stage: "free_group_copy".into(),
            ok: true,
            message: format!(
                "已整理 {} 个 SA 邮箱（每批 10 个可一键复制粘贴至 Google 免费群组 {}）",
                report.target_sa_emails.len(),
                if ge.is_empty() {
                    "groups.google.com"
                } else {
                    ge
                }
            ),
        });

        let admin_id = req.drive_admin_account_id.trim();
        if admin_id.is_empty() {
            report.steps.push(SaProvisionStepLog {
                stage: "drive_grant_manual".into(),
                ok: true,
                message: format!(
                    "未填写共享盘管理员账号：已跳过自动加群到网盘，请稍后手动将群组 {} 添加到目标共享盘",
                    if ge.is_empty() { "（你的免费群组邮箱）" } else { ge }
                ),
            });
            return Ok(false);
        }
        if !req.grant_group_to_drives || ge.is_empty() || target_drives.is_empty() {
            return Ok(false);
        }

        let admin_acc = self
            .db
            .get_account(admin_id)
            .await?
            .ok_or_else(|| anyhow!("所选共享盘管理员账号不存在"))?;
        if admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }
        self.grant_group_to_drives(
            &admin_acc,
            target_drives,
            ge,
            norm_role,
            "免费群组",
            "正在将免费群组",
            "加入网盘",
            ctx,
            report,
        )
        .await
    }

    async fn provision_phase_b_org_group(
        &self,
        req: &SaProvisionRunReq,
        norm_role: &str,
        target_drives: &[DriveRecord],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        let ge = req.group_email.trim();
        if ge.is_empty() {
            bail!("域名组织群组模式必须填写目标群组邮箱（例如 sa-pool@your-domain.com）");
        }
        let org_acc = self
            .db
            .get_account(req.org_group_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("请选择域名群组管理员 OAuth 账号"))?;

        self.update_job_progress(
            ctx.job_id,
            format!("检查/创建域名组织群组 {}...", ge),
            0,
            Some(report.target_sa_emails.len()),
        );
        let group_handle = self
            .gdrive
            .org_ensure_group(&org_acc, ge, &req.group_name, req.create_group_if_missing)
            .await?;
        let ci_res = if group_handle.starts_with("groups/") {
            Some(group_handle.as_str())
        } else {
            None
        };
        report.steps.push(SaProvisionStepLog {
            stage: "org_group".into(),
            ok: true,
            message: format!("域名群组 {} 已就绪 ({})", ge, group_handle),
        });

        self.sync_org_group_members(&org_acc, ge, ci_res, ctx, report)
            .await;

        if report.cancelled {
            return Ok(false);
        }
        let admin_id = req.drive_admin_account_id.trim();
        if admin_id.is_empty() {
            report.steps.push(SaProvisionStepLog {
                stage: "drive_grant_manual".into(),
                ok: true,
                message: format!(
                    "未填写共享盘管理员账号：SA 已全部自动加入群组 {}，请稍后手动将该群组添加到目标共享盘",
                    ge
                ),
            });
            return Ok(false);
        }
        if target_drives.is_empty() {
            return Ok(false);
        }

        let admin_acc = self
            .db
            .get_account(admin_id)
            .await?
            .ok_or_else(|| anyhow!("共享盘管理员账号不存在"))?;
        if admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }
        self.grant_group_to_drives(
            &admin_acc,
            target_drives,
            ge,
            norm_role,
            "域名群组",
            "正在将域名群组",
            "授权到网盘",
            ctx,
            report,
        )
        .await
    }

    async fn sync_org_group_members(
        &self,
        org_acc: &GoogleAccount,
        ge: &str,
        ci_res: Option<&str>,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) {
        let emails = report.target_sa_emails.clone();
        for (idx, email) in emails.iter().enumerate() {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            self.update_job_progress(
                ctx.job_id,
                format!("拉 SA 入组织群组 ({}/{})：{}", idx + 1, emails.len(), email),
                idx,
                Some(emails.len()),
            );
            match self
                .gdrive
                .org_add_group_member(org_acc, ge, ci_res, email)
                .await
            {
                Ok(true) => {
                    report.group_members_added += 1;
                    gentle_throttle_sleep(550, 200).await;
                }
                Ok(false) => {
                    report.group_members_skipped += 1;
                }
                Err(e) => {
                    report
                        .errors
                        .push(format!("拉入组织群组失败 ({}): {}", email, e));
                }
            }
        }
        report.steps.push(SaProvisionStepLog {
            stage: "org_group_members".into(),
            ok: true,
            message: format!(
                "域名群组 {} 成员同步完成：新增 {}，已存在跳过 {}",
                ge, report.group_members_added, report.group_members_skipped
            ),
        });
    }

    #[allow(clippy::too_many_arguments)]
    async fn grant_group_to_drives(
        &self,
        admin_acc: &GoogleAccount,
        target_drives: &[DriveRecord],
        ge: &str,
        norm_role: &str,
        group_kind_label: &str,
        progress_prefix: &str,
        progress_verb: &str,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        let mut granted_any = false;
        for (idx, drv) in target_drives.iter().enumerate() {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            self.update_job_progress(
                ctx.job_id,
                format!(
                    "{} {} {}「{}」...",
                    progress_prefix, ge, progress_verb, drv.drive_name
                ),
                idx,
                Some(target_drives.len()),
            );
            match self
                .grant_or_update_drive_entity(
                    admin_acc,
                    &drv.drive_id,
                    &drv.drive_name,
                    "group",
                    ge,
                    norm_role,
                    report,
                )
                .await
            {
                Ok(()) => granted_any = true,
                Err(e) => {
                    let msg = format!(
                        "授权{}到网盘「{}」失败: {}",
                        group_kind_label, drv.drive_name, e
                    );
                    report.errors.push(msg.clone());
                    report.steps.push(SaProvisionStepLog {
                        stage: "drive_grant".into(),
                        ok: false,
                        message: msg,
                    });
                }
            }
        }
        Ok(granted_any)
    }

    async fn provision_phase_b_direct_sa(
        &self,
        req: &SaProvisionRunReq,
        norm_role: &str,
        target_drives: &[DriveRecord],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        if target_drives.is_empty() {
            bail!("管理员直加 SA 模式请至少勾选 1 个目标共享盘");
        }
        if report.target_sa_emails.is_empty() {
            bail!("没有可供授权的 Service Account 邮箱");
        }
        let admin_acc = self
            .db
            .get_account(req.drive_admin_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("请选择共享盘管理员 OAuth 账号"))?;
        if admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }

        let total_ops = target_drives.len() * report.target_sa_emails.len();
        let mut done_ops = 0usize;
        let mut granted_any = false;

        for drv in target_drives {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            if self
                .provision_direct_sa_on_drive(
                    &admin_acc,
                    drv,
                    norm_role,
                    total_ops,
                    &mut done_ops,
                    ctx,
                    report,
                )
                .await
            {
                granted_any = true;
            }
        }
        Ok(granted_any)
    }

    #[allow(clippy::too_many_arguments)]
    async fn provision_direct_sa_on_drive(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        norm_role: &str,
        total_ops: usize,
        done_ops: &mut usize,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> bool {
        self.update_job_progress(
            ctx.job_id,
            format!("校验网盘「{}」管理员权限与 600 成员水位...", drv.drive_name),
            *done_ops,
            Some(total_ops),
        );

        let target_count = report.target_sa_emails.len();
        match self
            .gdrive
            .get_drive_admin_meta(admin_acc, &drv.drive_id)
            .await
        {
            Ok((true, _)) => {}
            Ok((false, _)) => {
                let msg = format!(
                    "跳过网盘「{}」：当前账号不是该共享盘管理员（canManageMembers=false）",
                    drv.drive_name
                );
                report.errors.push(msg.clone());
                report.steps.push(SaProvisionStepLog {
                    stage: "drive_check".into(),
                    ok: false,
                    message: msg,
                });
                *done_ops += target_count;
                return false;
            }
            Err(e) => {
                report
                    .errors
                    .push(format!("检查网盘「{}」管理权限失败: {}", drv.drive_name, e));
                *done_ops += target_count;
                return false;
            }
        }

        let existing_perms = match self
            .gdrive
            .list_drive_permissions(admin_acc, &drv.drive_id)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                report
                    .errors
                    .push(format!("获取网盘「{}」成员列表失败: {}", drv.drive_name, e));
                *done_ops += target_count;
                return false;
            }
        };

        let existing_by_email: HashMap<String, &DrivePermissionBrief> = existing_perms
            .iter()
            .map(|p| (p.email_address.trim().to_lowercase(), p))
            .collect();

        let new_unique = report
            .target_sa_emails
            .iter()
            .filter(|em| !existing_by_email.contains_key(&em.to_lowercase()))
            .count();
        if let Err(e) =
            GoogleDriveHub::check_drive_member_headroom(existing_perms.len(), new_unique, 595)
        {
            let msg = format!("网盘「{}」：{}", drv.drive_name, e);
            report.errors.push(msg.clone());
            report.steps.push(SaProvisionStepLog {
                stage: "headroom".into(),
                ok: false,
                message: msg,
            });
            *done_ops += target_count;
            return false;
        }

        let mut drv_created = 0usize;
        let mut drv_updated = 0usize;
        let mut drv_skipped = 0usize;
        let mut granted_any = false;
        let emails = report.target_sa_emails.clone();

        for email in &emails {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            *done_ops += 1;
            self.update_job_progress(
                ctx.job_id,
                format!(
                    "直加 SA 到「{}」({}/{})：{}",
                    drv.drive_name, *done_ops, total_ops, email
                ),
                *done_ops,
                Some(total_ops),
            );
            let existing = existing_by_email.get(&email.to_lowercase()).copied();
            if self
                .apply_direct_sa_permission(
                    admin_acc,
                    drv,
                    email,
                    norm_role,
                    existing,
                    &mut drv_created,
                    &mut drv_updated,
                    &mut drv_skipped,
                    report,
                )
                .await
            {
                granted_any = true;
            }
        }

        report.steps.push(SaProvisionStepLog {
            stage: "direct_sa".into(),
            ok: true,
            message: format!(
                "网盘「{}」直加完成：新增 {}，更新 {}，已存在跳过 {}",
                drv.drive_name, drv_created, drv_updated, drv_skipped
            ),
        });
        granted_any
    }

    #[allow(clippy::too_many_arguments)]
    async fn apply_direct_sa_permission(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        email: &str,
        norm_role: &str,
        existing: Option<&DrivePermissionBrief>,
        drv_created: &mut usize,
        drv_updated: &mut usize,
        drv_skipped: &mut usize,
        report: &mut SaProvisionRunReport,
    ) -> bool {
        if let Some(ex) = existing {
            if ex.role.eq_ignore_ascii_case(norm_role) {
                *drv_skipped += 1;
                report.drive_perms_skipped += 1;
                return false;
            }
            let ok = match self
                .gdrive
                .update_drive_permission(admin_acc, &drv.drive_id, &ex.id, norm_role)
                .await
            {
                Ok(()) => {
                    *drv_updated += 1;
                    report.drive_perms_updated += 1;
                    true
                }
                Err(e) => {
                    report.errors.push(format!(
                        "更新 {} 在「{}」的角色失败: {}",
                        email, drv.drive_name, e
                    ));
                    false
                }
            };
            gentle_throttle_sleep(950, 250).await;
            return ok;
        }

        let ok = match self
            .gdrive
            .create_drive_permission(admin_acc, &drv.drive_id, "user", email, norm_role)
            .await
        {
            Ok(()) => {
                *drv_created += 1;
                report.drive_perms_created += 1;
                true
            }
            Err(e) => {
                report.errors.push(format!(
                    "直加 {} 到「{}」失败: {}",
                    email, drv.drive_name, e
                ));
                false
            }
        };
        gentle_throttle_sleep(1050, 300).await;
        ok
    }

    // Phase C: auto-refresh real drive role cache

    async fn provision_phase_c_refresh_roles(
        &self,
        target_drives: &[DriveRecord],
        target_accounts: &[GoogleAccount],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<()> {
        self.update_job_progress(
            ctx.job_id,
            "等待权限生效并自动复检共享盘真实角色...",
            0,
            Some(target_accounts.len() * target_drives.len()),
        );
        tokio::time::sleep(Duration::from_millis(1500)).await;
        self.refresh_sa_drive_role_cache(target_drives, target_accounts, Some(ctx.ctrl))
            .await?;
        report.steps.push(SaProvisionStepLog {
            stage: "role_probe".into(),
            ok: true,
            message: format!(
                "已自动刷新 {} 个 SA × {} 个网盘的真实云端角色缓存",
                target_accounts.len(),
                target_drives.len()
            ),
        });
        Ok(())
    }
}
