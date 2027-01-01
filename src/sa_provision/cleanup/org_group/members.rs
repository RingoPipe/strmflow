use super::super::{CleanupJobCtx, CleanupRunOutput, CleanupTargets};
use crate::models::{GoogleAccount, OrgGroupCleanupMemberItem, SaProvisionStepLog};
use crate::sa_provision::helpers::{
    gentle_throttle_sleep, is_not_found_error, sanitize_error_for_log,
};
use crate::sa_provision::SaProvisionService;

impl SaProvisionService {
    pub(super) async fn cleanup_remove_org_group_members(
        &self,
        org_acc: &GoogleAccount,
        targets: &CleanupTargets<'_>,
        dry_run: bool,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) {
        let ge_trimmed = targets.ge_trimmed;
        let errors_before = out.report.errors.len();
        if !dry_run && ctx.is_cancelled().await {
            out.report.cancelled = true;
            return;
        }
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
                let raw_err = format!("{:#}", e);
                if is_not_found_error(&raw_err) {
                    out.report.steps.push(SaProvisionStepLog {
                        stage: "org_group_members".into(),
                        ok: true,
                        message: format!("域名群组 {} 已不存在，跳过成员移出", ge_trimmed),
                    });
                    return;
                }
                out.failure_tracker.block_all_accounts();
                let msg = format!(
                    "查询域名群组 {} 成员失败: {}",
                    ge_trimmed,
                    sanitize_error_for_log(&raw_err)
                );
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
            .filter(|m| targets.emails_lower.contains(&m.trim().to_lowercase()))
            .collect();
        out.report.org_group_members_matched = matched_members.len();

        let total = matched_members.len();
        for (m_idx, mem) in matched_members.iter().enumerate() {
            if !self
                .remove_single_org_group_member(
                    org_acc,
                    OrgGroupMemberRemoval {
                        group_email: ge_trimmed,
                        member_email: mem,
                        index: m_idx,
                        total,
                        dry_run,
                    },
                    ctx,
                    out,
                )
                .await
            {
                break;
            }
        }

        record_org_group_members_stage_step(ge_trimmed, dry_run, errors_before, out);
    }

    async fn remove_single_org_group_member(
        &self,
        org_acc: &GoogleAccount,
        item: OrgGroupMemberRemoval<'_>,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) -> bool {
        if item.dry_run {
            out.report
                .org_group_members
                .push(OrgGroupCleanupMemberItem {
                    group_email: item.group_email.to_string(),
                    member_email: item.member_email.to_string(),
                    removed: false,
                    error: String::new(),
                });
            return true;
        }
        if ctx.is_cancelled().await {
            out.report.cancelled = true;
            return false;
        }
        ctx.update_progress(
            self,
            format!(
                "阶段 2 · 从群组移出 SA ({}/{})...",
                item.index + 1,
                item.total
            ),
            item.index + 1,
            Some(item.total),
        );
        match self
            .gdrive
            .admin()
            .org_remove_group_member(org_acc, item.group_email, item.member_email)
            .await
        {
            Ok(()) => {
                out.report.org_group_members_removed += 1;
                out.report
                    .org_group_members
                    .push(OrgGroupCleanupMemberItem {
                        group_email: item.group_email.to_string(),
                        member_email: item.member_email.to_string(),
                        removed: true,
                        error: String::new(),
                    });
            }
            Err(e) => {
                out.failure_tracker.block_email(item.member_email);
                let emsg = sanitize_error_for_log(&e.to_string());
                out.report.errors.push(format!(
                    "从群组 {} 移出 {} 失败: {}",
                    item.group_email, item.member_email, emsg
                ));
                out.report
                    .org_group_members
                    .push(OrgGroupCleanupMemberItem {
                        group_email: item.group_email.to_string(),
                        member_email: item.member_email.to_string(),
                        removed: false,
                        error: emsg,
                    });
            }
        }
        if gentle_throttle_sleep(400, 150, ctx.ctrl.map(std::sync::Arc::as_ref)).await {
            out.report.cancelled = true;
            return false;
        }
        true
    }
}

struct OrgGroupMemberRemoval<'a> {
    group_email: &'a str,
    member_email: &'a str,
    index: usize,
    total: usize,
    dry_run: bool,
}

fn record_org_group_members_stage_step(
    ge_trimmed: &str,
    dry_run: bool,
    errors_before: usize,
    out: &mut CleanupRunOutput<'_>,
) {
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
