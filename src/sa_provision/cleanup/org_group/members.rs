use super::super::{CleanupJobCtx, CleanupRunOutput, CleanupTargets};
use crate::models::{GoogleAccount, OrgGroupCleanupMemberItem, SaProvisionStepLog};
use crate::sa_provision::helpers::gentle_throttle_sleep;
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
}
