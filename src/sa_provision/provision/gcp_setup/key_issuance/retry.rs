use super::super::ProvisionJobCtx;
use crate::gdrive::ParsedServiceAccountJson;
use crate::models::{GoogleAccount, SaProvisionRunReport};
use crate::sa_provision::helpers::{gentle_throttle_sleep, is_retryable_sa_key_error};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;

const SA_KEY_RETRY_DELAYS_MS: &[u64] = &[1500, 2500, 4000, 6000, 8000];

impl SaProvisionService {
    pub(super) async fn create_sa_key_with_retries(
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
}
