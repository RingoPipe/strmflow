use super::super::{CleanupJobCtx, CleanupRunOutput};
use crate::models::{GoogleAccount, SaCleanupReq, SaProvisionStepLog};
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;

impl SaProvisionService {
    pub(super) async fn cleanup_delete_org_group(
        &self,
        org_acc: &GoogleAccount,
        ge_trimmed: &str,
        req: &SaCleanupReq,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) {
        if req.dry_run {
            out.report.org_group_will_delete = true;
            out.report.steps.push(SaProvisionStepLog {
                stage: "org_group_delete".into(),
                ok: true,
                message: format!("域名群组删除预览：确认后将永久删除域名群组 {}", ge_trimmed),
            });
            return;
        }
        if ctx.is_cancelled().await {
            out.report.cancelled = true;
            return;
        }
        out.report.org_group_will_delete = true;

        ctx.update_progress(
            self,
            format!("阶段 2 · 正在删除域名群组 {}...", ge_trimmed),
            0,
            Some(1),
        );
        match self
            .gdrive
            .admin()
            .org_delete_group(org_acc, ge_trimmed)
            .await
        {
            Ok(()) => {
                out.report.org_group_deleted = true;
                out.report.steps.push(SaProvisionStepLog {
                    stage: "org_group_delete".into(),
                    ok: true,
                    message: format!("已永久删除域名群组 {}", ge_trimmed),
                });
            }
            Err(e) => {
                if !req.remove_from_org_group {
                    out.failure_tracker.block_all_accounts();
                } else {
                    out.failure_tracker.block_pool();
                }
                let msg = format!(
                    "删除域名群组 {} 失败: {}",
                    ge_trimmed,
                    sanitize_error_for_log(&e.to_string())
                );
                out.report.errors.push(msg.clone());
                out.report.steps.push(SaProvisionStepLog {
                    stage: "org_group_delete".into(),
                    ok: false,
                    message: msg,
                });
            }
        }
    }
}
