use super::{CleanupJobCtx, CleanupRunOutput, CleanupTargets};
use crate::models::{GoogleAccount, OrgGroupCleanupMemberItem, SaCleanupReq, SaProvisionStepLog};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};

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
            .db
            .get_account(req.org_group_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("阶段 2（域名群组清理）请选择域名群组管理员账号（角色 C）"))?;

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

    async fn cleanup_remove_org_group_members(
        &self,
        org_acc: &GoogleAccount,
        targets: &CleanupTargets<'_>,
        dry_run: bool,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) {
        let ge_trimmed = targets.ge_trimmed;
        let target_sa_emails_lower = targets.emails_lower;
        let errors_before = out.report.errors.len();
        ctx.update_progress(
            self,
            format!("阶段 2 · 查询域名群组 {} 成员列表...", ge_trimmed),
            0,
            None,
        );
        let members = match self
            .gdrive
            .admin()
            .org_list_group_members(org_acc, ge_trimmed)
            .await
        {
            Ok(m) => m,
            Err(e) => {
                out.failure_tracker.block_all_accounts();
                let msg = format!("查询域名群组 {} 成员失败: {}", ge_trimmed, e);
                out.report.errors.push(msg.clone());
                out.report.steps.push(SaProvisionStepLog {
                    stage: "org_group_members".into(),
                    ok: false,
                    message: msg,
                });
                return;
            }
        };

        let matched_members: Vec<String> = members
            .into_iter()
            .filter(|m| target_sa_emails_lower.contains(&m.trim().to_lowercase()))
            .collect();
        out.report.org_group_members_matched = matched_members.len();

        for (m_idx, mem) in matched_members.iter().enumerate() {
            if dry_run {
                out.report
                    .org_group_members
                    .push(OrgGroupCleanupMemberItem {
                        group_email: ge_trimmed.to_string(),
                        member_email: mem.clone(),
                        removed: false,
                        error: String::new(),
                    });
                continue;
            }
            if ctx.is_cancelled().await {
                out.report.cancelled = true;
                break;
            }
            ctx.update_progress(
                self,
                format!(
                    "阶段 2 · 从群组移出 SA ({}/{})...",
                    m_idx + 1,
                    matched_members.len()
                ),
                m_idx + 1,
                Some(matched_members.len()),
            );
            match self
                .gdrive
                .admin()
                .org_remove_group_member(org_acc, ge_trimmed, mem)
                .await
            {
                Ok(()) => {
                    out.report.org_group_members_removed += 1;
                    out.report
                        .org_group_members
                        .push(OrgGroupCleanupMemberItem {
                            group_email: ge_trimmed.to_string(),
                            member_email: mem.clone(),
                            removed: true,
                            error: String::new(),
                        });
                }
                Err(e) => {
                    out.failure_tracker.block_email(mem);
                    let emsg = e.to_string();
                    out.report
                        .errors
                        .push(format!("从群组 {} 移出 {} 失败: {}", ge_trimmed, mem, emsg));
                    out.report
                        .org_group_members
                        .push(OrgGroupCleanupMemberItem {
                            group_email: ge_trimmed.to_string(),
                            member_email: mem.clone(),
                            removed: false,
                            error: emsg,
                        });
                }
            }
            if gentle_throttle_sleep(400, 150, ctx.ctrl.map(std::sync::Arc::as_ref)).await {
                out.report.cancelled = true;
                break;
            }
        }

        let stage_ok = out.report.errors.len() == errors_before;
        out.report.steps.push(SaProvisionStepLog {
            stage: "org_group_members".into(),
            ok: stage_ok,
            message: if dry_run {
                format!(
                    "域名群组 {} 成员预览：匹配到 {} 个池内 SA 待移出",
                    ge_trimmed, out.report.org_group_members_matched
                )
            } else {
                format!(
                    "域名群组 {} 移出完成：已移出 {} / {} 个 SA",
                    ge_trimmed,
                    out.report.org_group_members_removed,
                    out.report.org_group_members_matched
                )
            },
        });
    }

    async fn cleanup_delete_org_group(
        &self,
        org_acc: &GoogleAccount,
        ge_trimmed: &str,
        req: &SaCleanupReq,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) {
        out.report.org_group_will_delete = true;
        if req.dry_run {
            out.report.steps.push(SaProvisionStepLog {
                stage: "org_group_delete".into(),
                ok: true,
                message: format!("域名群组删除预览：确认后将永久删除域名群组 {}", ge_trimmed),
            });
            return;
        }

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
                let msg = format!("删除域名群组 {} 失败: {}", ge_trimmed, e);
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
