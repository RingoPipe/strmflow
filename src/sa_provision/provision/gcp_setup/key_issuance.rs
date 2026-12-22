use super::{ProvisionJobCtx, SaCreationBatchCtx};
use crate::gdrive::ParsedServiceAccountJson;
use crate::models::{
    GoogleAccount, GoogleAuthType, SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog,
};
use crate::sa_provision::helpers::{gentle_throttle_sleep, is_retryable_sa_key_error};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use chrono::Utc;
use uuid::Uuid;

const SA_KEY_RETRY_DELAYS_MS: &[u64] = &[1500, 2500, 4000, 6000, 8000];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChunkKeyOutcome {
    Completed,
    DbWriteFailed,
}

impl SaProvisionService {
    pub(super) async fn issue_sa_keys_for_chunk(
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
}
