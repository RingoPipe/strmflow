mod delete;
mod members;

use super::{CleanupJobCtx, CleanupRunOutput, CleanupTargets};
use crate::models::{SaCleanupReq, SaProvisionStepLog};
use crate::sa_provision::helpers::is_valid_group_email_for_revoke;
use crate::sa_provision::SaProvisionService;
use anyhow::{bail, Result};

impl SaProvisionService {
    pub(super) async fn cleanup_stage_2_org_group(
        &self,
        req: &SaCleanupReq,
        targets: &CleanupTargets<'_>,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) -> Result<()> {
        let ge_trimmed = targets.ge_trimmed;
        if ge_trimmed.is_empty() {
            bail!("阶段 2（域名群组清理）请填写或选择目标域名群组邮箱");
        }
        if !is_valid_group_email_for_revoke(ge_trimmed) {
            bail!(
                "阶段 2（域名群组清理）群组邮箱 '{}' 不是有效的群组地址（已禁止将个人 Gmail 作为群组清理）",
                ge_trimmed
            );
        }
        if targets.is_free_group {
            out.report.steps.push(SaProvisionStepLog {
                stage: "org_group_free_notice".into(),
                ok: true,
                message: if targets.is_individual_sa_mode {
                    format!(
                        "检测到 {} 为免费 @googlegroups.com 群组：Google 不开放成员删除 API，单/多选 SA 模式不会将整个群组踢出共享盘（保护群内其他成员）；请点下方快捷入口手动从该群移除所选 {} 个 SA",
                        ge_trimmed,
                        targets.accounts.len()
                    )
                } else {
                    format!(
                        "检测到 {} 为免费 @googlegroups.com 群组：Google 不开放成员删除 API，无法自动清理群内成员；但已在阶段 1 直接从共享盘移出使其立即失效（如需手动清空群成员请使用快捷入口）",
                        ge_trimmed
                    )
                },
            });
            return Ok(());
        }

        let org_acc = self
            .resolve_oauth_admin_account(
                &req.org_group_account_id,
                req.dry_run,
                "阶段 2（域名群组清理）请选择域名群组管理员账号（角色 C）",
                "阶段 2（域名群组清理）域名群组管理员账号必须是人类 OAuth 账号",
            )
            .await?;

        if req.remove_from_org_group && !targets.emails_lower.is_empty() {
            self.cleanup_remove_org_group_members(&org_acc, targets, req.dry_run, ctx, out)
                .await;
        }

        if !out.report.cancelled && req.delete_org_group && !targets.is_individual_sa_mode {
            self.cleanup_delete_org_group(&org_acc, ge_trimmed, req, ctx, out)
                .await;
        }
        Ok(())
    }
}
