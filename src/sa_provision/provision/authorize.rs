use super::ProvisionJobCtx;
use crate::models::{
    DrivePermissionBrief, DriveRecord, GoogleAccount, SaProvisionRunReport, SaProvisionRunReq,
    SaProvisionStepLog,
};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;

struct GroupDriveGrantSpec<'a> {
    group_email: &'a str,
    norm_role: &'a str,
    group_kind_label: &'a str,
    progress_prefix: &'a str,
    progress_verb: &'a str,
}

struct DirectSaDriveProgress {
    total_ops: usize,
    done_ops: usize,
}

struct DirectSaPermTarget<'a> {
    drv: &'a DriveRecord,
    email: &'a str,
    norm_role: &'a str,
    existing: Option<&'a DrivePermissionBrief>,
}

#[derive(Default)]
struct DriveDirectSaCounters {
    created: usize,
    updated: usize,
    skipped: usize,
}

impl SaProvisionService {
    pub(super) async fn provision_phase_b_authorize(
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
            GroupDriveGrantSpec {
                group_email: ge,
                norm_role,
                group_kind_label: "免费群组",
                progress_prefix: "正在将免费群组",
                progress_verb: "加入网盘",
            },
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
            .admin()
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
            GroupDriveGrantSpec {
                group_email: ge,
                norm_role,
                group_kind_label: "域名群组",
                progress_prefix: "正在将域名群组",
                progress_verb: "授权到网盘",
            },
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
                .admin()
                .org_add_group_member(org_acc, ge, ci_res, email)
                .await
            {
                Ok(true) => {
                    report.group_members_added += 1;
                    if gentle_throttle_sleep(550, 200, Some(ctx.ctrl)).await {
                        report.cancelled = true;
                        break;
                    }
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

    async fn grant_group_to_drives(
        &self,
        admin_acc: &GoogleAccount,
        target_drives: &[DriveRecord],
        spec: GroupDriveGrantSpec<'_>,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        let GroupDriveGrantSpec {
            group_email: ge,
            norm_role,
            group_kind_label,
            progress_prefix,
            progress_verb,
        } = spec;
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
                    crate::sa_provision::permissions::DriveEntityGrant {
                        drive_id: &drv.drive_id,
                        drive_name: &drv.drive_name,
                        perm_type: "group",
                        email: ge,
                        target_role: norm_role,
                    },
                    Some(ctx.ctrl),
                    report,
                )
                .await
            {
                Ok(()) => {
                    granted_any = true;
                    if report.cancelled {
                        break;
                    }
                }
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

        let mut progress = DirectSaDriveProgress {
            total_ops: target_drives.len() * report.target_sa_emails.len(),
            done_ops: 0,
        };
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
                    &mut progress,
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

    async fn provision_direct_sa_on_drive(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        norm_role: &str,
        progress: &mut DirectSaDriveProgress,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> bool {
        let total_ops = progress.total_ops;
        let done_ops = &mut progress.done_ops;
        self.update_job_progress(
            ctx.job_id,
            format!("校验网盘「{}」管理员权限与 600 成员水位...", drv.drive_name),
            *done_ops,
            Some(total_ops),
        );

        let target_count = report.target_sa_emails.len();
        match self
            .gdrive
            .admin()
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
            .admin()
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
            crate::gdrive::check_drive_member_headroom(existing_perms.len(), new_unique, 595)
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

        let mut counters = DriveDirectSaCounters::default();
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
                    DirectSaPermTarget {
                        drv,
                        email,
                        norm_role,
                        existing,
                    },
                    Some(ctx.ctrl),
                    &mut counters,
                    report,
                )
                .await
            {
                granted_any = true;
            }
            if report.cancelled {
                break;
            }
        }

        report.steps.push(SaProvisionStepLog {
            stage: "direct_sa".into(),
            ok: true,
            message: format!(
                "网盘「{}」直加完成：新增 {}，更新 {}，已存在跳过 {}",
                drv.drive_name, counters.created, counters.updated, counters.skipped
            ),
        });
        granted_any
    }

    async fn apply_direct_sa_permission(
        &self,
        admin_acc: &GoogleAccount,
        target: DirectSaPermTarget<'_>,
        control: Option<&crate::job_control::JobControl>,
        counters: &mut DriveDirectSaCounters,
        report: &mut SaProvisionRunReport,
    ) -> bool {
        let DirectSaPermTarget {
            drv,
            email,
            norm_role,
            existing,
        } = target;
        if let Some(ex) = existing {
            if ex.role.eq_ignore_ascii_case(norm_role) {
                counters.skipped += 1;
                report.drive_perms_skipped += 1;
                return false;
            }
            let ok = match self
                .gdrive
                .admin()
                .update_drive_permission(admin_acc, &drv.drive_id, &ex.id, norm_role)
                .await
            {
                Ok(()) => {
                    counters.updated += 1;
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
            if gentle_throttle_sleep(950, 250, control).await {
                report.cancelled = true;
            }
            return ok;
        }

        let ok = match self
            .gdrive
            .admin()
            .create_drive_permission(admin_acc, &drv.drive_id, "user", email, norm_role)
            .await
        {
            Ok(()) => {
                counters.created += 1;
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
        if gentle_throttle_sleep(1050, 300, control).await {
            report.cancelled = true;
        }
        ok
    }
}
