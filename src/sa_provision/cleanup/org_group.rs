use super::{CleanupFailureTracker, CleanupJobCtx};
use crate::models::{
    GoogleAccount, OrgGroupCleanupMemberItem, SaCleanupReport, SaCleanupReq, SaProvisionStepLog,
};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;

impl SaProvisionService {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn cleanup_stage_2_org_group(
        &self,
        req: &SaCleanupReq,
        ge_trimmed: &str,
        is_free_group: bool,
        is_individual_sa_mode: bool,
        target_sa_count: usize,
        target_sa_emails_lower: &HashSet<String>,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> Result<()> {
        if ge_trimmed.is_empty() {
            bail!("阶段 2（域名群组清理）请填写或选择目标域名群组邮箱");
        }
        if is_free_group {
            report.steps.push(SaProvisionStepLog {
                stage: "org_group_free_notice".into(),
                ok: true,
                message: if is_individual_sa_mode {
                    format!(
                        "检测到 {} 为免费 @googlegroups.com 群组：Google 不开放成员删除 API，单/多选 SA 模式不会将整个群组踢出共享盘（保护群内其他成员）；请点下方快捷入口手动从该群移除所选 {} 个 SA",
                        ge_trimmed, target_sa_count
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

        if req.remove_from_org_group && !target_sa_emails_lower.is_empty() {
            self.cleanup_remove_org_group_members(
                &org_acc,
                ge_trimmed,
                target_sa_emails_lower,
                req.dry_run,
                ctx,
                failure_tracker,
                report,
            )
            .await;
        }

        if !report.cancelled && req.delete_org_group && !is_individual_sa_mode {
            self.cleanup_delete_org_group(
                &org_acc,
                ge_trimmed,
                req.remove_from_org_group,
                req.dry_run,
                ctx,
                failure_tracker,
                report,
            )
            .await;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_remove_org_group_members(
        &self,
        org_acc: &GoogleAccount,
        ge_trimmed: &str,
        target_sa_emails_lower: &HashSet<String>,
        dry_run: bool,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) {
        let errors_before = report.errors.len();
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
                failure_tracker.block_all_accounts();
                let msg = format!("查询域名群组 {} 成员失败: {}", ge_trimmed, e);
                report.errors.push(msg.clone());
                report.steps.push(SaProvisionStepLog {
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
        report.org_group_members_matched = matched_members.len();

        for (m_idx, mem) in matched_members.iter().enumerate() {
            if dry_run {
                report.org_group_members.push(OrgGroupCleanupMemberItem {
                    group_email: ge_trimmed.to_string(),
                    member_email: mem.clone(),
                    removed: false,
                    error: String::new(),
                });
                continue;
            }
            if ctx.is_cancelled().await {
                report.cancelled = true;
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
                    report.org_group_members_removed += 1;
                    report.org_group_members.push(OrgGroupCleanupMemberItem {
                        group_email: ge_trimmed.to_string(),
                        member_email: mem.clone(),
                        removed: true,
                        error: String::new(),
                    });
                }
                Err(e) => {
                    failure_tracker.block_email(mem);
                    let emsg = e.to_string();
                    report
                        .errors
                        .push(format!("从群组 {} 移出 {} 失败: {}", ge_trimmed, mem, emsg));
                    report.org_group_members.push(OrgGroupCleanupMemberItem {
                        group_email: ge_trimmed.to_string(),
                        member_email: mem.clone(),
                        removed: false,
                        error: emsg,
                    });
                }
            }
            if gentle_throttle_sleep(400, 150, ctx.ctrl.map(std::sync::Arc::as_ref)).await {
                report.cancelled = true;
                break;
            }
        }

        let stage_ok = report.errors.len() == errors_before;
        report.steps.push(SaProvisionStepLog {
            stage: "org_group_members".into(),
            ok: stage_ok,
            message: if dry_run {
                format!(
                    "域名群组 {} 成员预览：匹配到 {} 个池内 SA 待移出",
                    ge_trimmed, report.org_group_members_matched
                )
            } else {
                format!(
                    "域名群组 {} 移出完成：已移出 {} / {} 个 SA",
                    ge_trimmed, report.org_group_members_removed, report.org_group_members_matched
                )
            },
        });
    }

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_delete_org_group(
        &self,
        org_acc: &GoogleAccount,
        ge_trimmed: &str,
        remove_from_org_group: bool,
        dry_run: bool,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) {
        report.org_group_will_delete = true;
        if dry_run {
            report.steps.push(SaProvisionStepLog {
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
                report.org_group_deleted = true;
                report.steps.push(SaProvisionStepLog {
                    stage: "org_group_delete".into(),
                    ok: true,
                    message: format!("已永久删除域名群组 {}", ge_trimmed),
                });
            }
            Err(e) => {
                if !remove_from_org_group {
                    failure_tracker.block_all_accounts();
                } else {
                    failure_tracker.block_pool();
                }
                let msg = format!("删除域名群组 {} 失败: {}", ge_trimmed, e);
                report.errors.push(msg.clone());
                report.steps.push(SaProvisionStepLog {
                    stage: "org_group_delete".into(),
                    ok: false,
                    message: msg,
                });
            }
        }
    }
}
