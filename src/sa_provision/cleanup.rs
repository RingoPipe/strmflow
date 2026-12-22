use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use crate::models::{
    AccountPool, DrivePermissionBrief, DriveRecord, GcpSaCleanupItem, GoogleAccount,
    LocalSaCleanupItem, OrgGroupCleanupMemberItem, SaCleanupReport, SaCleanupReq,
    SaProvisionStepLog, SaRevokeItem,
};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

struct CleanupJobCtx<'a> {
    job_id: &'a str,
    ctrl: Option<&'a Arc<JobControl>>,
}

#[derive(Default)]
struct CleanupFailureTracker {
    blocked_account_emails: HashSet<String>,
    block_all_local_sas: bool,
    block_pool_deletion: bool,
}

impl CleanupFailureTracker {
    fn block_email(&mut self, email: &str) {
        let normalized = email.trim().to_lowercase();
        if !normalized.is_empty() {
            self.blocked_account_emails.insert(normalized);
        }
        self.block_pool_deletion = true;
    }

    fn block_all_accounts(&mut self) {
        self.block_all_local_sas = true;
        self.block_pool_deletion = true;
    }

    fn block_pool(&mut self) {
        self.block_pool_deletion = true;
    }

    fn is_email_blocked(&self, email: &str) -> bool {
        self.block_all_local_sas
            || self
                .blocked_account_emails
                .contains(&email.trim().to_lowercase())
    }

    fn blocks_pool_deletion(&self) -> bool {
        self.block_pool_deletion
            || self.block_all_local_sas
            || !self.blocked_account_emails.is_empty()
    }
}

impl CleanupJobCtx<'_> {
    async fn is_cancelled(&self) -> bool {
        if let Some(c) = self.ctrl {
            c.wait_if_paused_or_cancelled().await
        } else {
            false
        }
    }

    fn update_progress(
        &self,
        svc: &SaProvisionService,
        message: impl Into<String>,
        current: usize,
        total: Option<usize>,
    ) {
        if !self.job_id.is_empty() {
            svc.update_job_progress(self.job_id, message, current, total);
        }
    }
}

impl SaProvisionService {
    /// Unified 4-stage cleanup pipeline with mandatory Dry-Run preview support:
    /// 1. Revoke Shared Drive permissions (direct SAs and/or group email — works for free `@googlegroups.com` too)
    /// 2. Remove SAs from Cloud Identity / Workspace org group (and optionally delete the org group itself)
    /// 3. Delete user-managed Service Accounts in GCP IAM (NEVER deletes GCP projects or default system SAs)
    /// 4. Delete StrmFlow local SA records and/or the pool itself (safely skipping SAs shared elsewhere)
    pub async fn run_sa_cleanup(&self, req: &SaCleanupReq) -> Result<SaCleanupReport> {
        let t0 = Instant::now();
        if !req.revoke_drive_permissions
            && !req.remove_from_org_group
            && !req.delete_org_group
            && !req.delete_gcp_sas
            && !req.delete_local_sas
            && !req.delete_pool
        {
            bail!("请至少勾选一项要清理的目标（共享盘权限、域名群组、GCP 云端 SA 或本地记录）");
        }

        let ge_trimmed = req.group_email.trim().to_string();
        let is_free_group =
            !ge_trimmed.is_empty() && GoogleDriveHub::is_free_google_group_email(&ge_trimmed);
        if is_free_group {
            let _ = self.record_free_group_history(&ge_trimmed).await;
        }

        let mut report = SaCleanupReport {
            dry_run: req.dry_run,
            is_free_google_group: is_free_group,
            free_group_manage_url: if is_free_group {
                GoogleDriveHub::free_google_group_manage_url(&ge_trimmed)
            } else {
                String::new()
            },
            org_group_email: ge_trimmed.clone(),
            ..Default::default()
        };

        let is_individual_sa_mode = req.pool_id.trim().is_empty() && !req.account_ids.is_empty();
        let (pool_opt, target_sa_accounts, target_sa_emails_lower) =
            self.resolve_cleanup_targets(req).await?;

        let job_guard = if !req.dry_run {
            let target_label = pool_opt
                .as_ref()
                .map(|p| p.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "SA 清理任务".to_string());
            Some(self.begin_job(
                "sa_cleanup",
                if req.pool_id.trim().is_empty() {
                    "sa-cleanup"
                } else {
                    req.pool_id.trim()
                },
                &target_label,
                "全链路清理 SA / 授权 / 群组",
                "正在按序安全清理选中目标...",
            ))
        } else {
            None
        };
        let job_id = job_guard
            .as_ref()
            .map(|g| g.id().to_string())
            .unwrap_or_default();
        let ctrl = job_guard.as_ref().map(|g| g.control());
        let ctx = CleanupJobCtx {
            job_id: &job_id,
            ctrl: ctrl.as_ref(),
        };

        let mut failure_tracker = CleanupFailureTracker::default();

        // Stage 1: Shared Drive Permission Revoke
        if req.revoke_drive_permissions {
            self.cleanup_stage_1_revoke_drives(
                req,
                &ge_trimmed,
                is_individual_sa_mode,
                &target_sa_accounts,
                &target_sa_emails_lower,
                &ctx,
                &mut failure_tracker,
                &mut report,
            )
            .await?;
        }

        // Stage 2: Org Group Cleanup (Mode 1)
        let effective_delete_org_group = req.delete_org_group && !is_individual_sa_mode;
        if !report.cancelled && (req.remove_from_org_group || effective_delete_org_group) {
            self.cleanup_stage_2_org_group(
                req,
                &ge_trimmed,
                is_free_group,
                is_individual_sa_mode,
                target_sa_accounts.len(),
                &target_sa_emails_lower,
                &ctx,
                &mut failure_tracker,
                &mut report,
            )
            .await?;
        }

        // Stage 3: GCP Cloud SA Deletion (keeps GCP Project)
        if !report.cancelled && req.delete_gcp_sas {
            self.cleanup_stage_3_gcp_sas(
                req,
                &target_sa_accounts,
                &ctx,
                &mut failure_tracker,
                &mut report,
            )
            .await?;
        }

        // Stage 4: Local StrmFlow Record Cleanup
        if !report.cancelled && (req.delete_local_sas || req.delete_pool) {
            self.cleanup_stage_4_local_records(
                req,
                pool_opt.as_ref(),
                is_individual_sa_mode,
                &target_sa_accounts,
                &failure_tracker,
                &mut report,
            )
            .await?;
        }

        report.total_matched = report.drive_matched
            + report.org_group_members_matched
            + usize::from(report.org_group_will_delete)
            + report.gcp_sas_matched
            + report.local_sas_matched
            + usize::from(report.pool_will_delete);
        report.total_executed = report.drive_revoked
            + report.org_group_members_removed
            + usize::from(report.org_group_deleted)
            + report.gcp_sas_deleted
            + report.local_sas_deleted
            + usize::from(report.pool_deleted);
        report.duration_ms = t0.elapsed().as_millis();

        if !req.dry_run {
            self.emit_log(
                if report.errors.is_empty() {
                    "SUCCESS"
                } else {
                    "WARN"
                },
                "AutoSA",
                format!(
                    "全链路清理结束：网盘收回 {}/{}，群组移出 {}/{}{}，GCP SA 删除 {}/{}，本地 SA 删除 {}/{}{}，错误 {} 条，耗时 {:.1}s",
                    report.drive_revoked,
                    report.drive_matched,
                    report.org_group_members_removed,
                    report.org_group_members_matched,
                    if report.org_group_deleted { " +删群" } else { "" },
                    report.gcp_sas_deleted,
                    report.gcp_sas_matched,
                    report.local_sas_deleted,
                    report.local_sas_matched,
                    if report.pool_deleted { " +删池" } else { "" },
                    report.errors.len(),
                    report.duration_ms as f64 / 1000.0
                ),
            );
        }

        Ok(report)
    }

    async fn resolve_cleanup_targets(
        &self,
        req: &SaCleanupReq,
    ) -> Result<(Option<AccountPool>, Vec<GoogleAccount>, HashSet<String>)> {
        let pool_id = req.pool_id.trim().to_string();
        let initial_acc_ids = req.account_ids.clone();
        self.db
            .run_blocking(move |db| {
                let pool_opt = if !pool_id.is_empty() {
                    db.get_pool(&pool_id)?
                } else {
                    None
                };
                let mut acc_ids: Vec<String> = initial_acc_ids;
                if let Some(ref p) = pool_opt {
                    for aid in &p.account_ids {
                        if !acc_ids.contains(aid) {
                            acc_ids.push(aid.clone());
                        }
                    }
                }
                let mut target_sa_accounts: Vec<GoogleAccount> = Vec::new();
                let mut target_sa_emails_lower: HashSet<String> = HashSet::new();
                for aid in &acc_ids {
                    let Some(acc) = db.get_account(aid.trim())? else {
                        continue;
                    };
                    if acc.is_service_account() && !acc.email.trim().is_empty() {
                        target_sa_emails_lower.insert(acc.email.trim().to_lowercase());
                        target_sa_accounts.push(acc);
                    }
                }
                Ok((pool_opt, target_sa_accounts, target_sa_emails_lower))
            })
            .await
    }

    // Stage 1: Shared Drive permission revoke

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_stage_1_revoke_drives(
        &self,
        req: &SaCleanupReq,
        ge_trimmed: &str,
        is_individual_sa_mode: bool,
        target_sa_accounts: &[GoogleAccount],
        target_sa_emails_lower: &HashSet<String>,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> Result<()> {
        let errors_before = report.errors.len();
        let admin_acc = self
            .db
            .get_account(req.drive_admin_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("阶段 1（共享盘收回）请选择共享盘管理员账号"))?;
        if !req.dry_run && admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }
        if req.drive_ids.is_empty() {
            bail!("阶段 1（共享盘收回）请至少勾选 1 个目标共享盘");
        }
        let mut drive_targets: HashSet<String> = target_sa_emails_lower.clone();
        // In individual SA cleanup mode (account_ids without pool_id), NEVER kick the entire
        // shared group off Shared Drives — only revoke direct permissions of the selected SAs.
        if !ge_trimmed.is_empty() && !is_individual_sa_mode {
            drive_targets.insert(ge_trimmed.to_lowercase());
        }
        if drive_targets.is_empty() {
            bail!("未找到任何待从共享盘收回的 SA 邮箱或群组邮箱");
        }

        let all_drives = self.db.list_drives().await?;
        let target_drives: Vec<DriveRecord> = req
            .drive_ids
            .iter()
            .filter_map(|did| {
                all_drives
                    .iter()
                    .find(|d| d.drive_id == did.trim())
                    .cloned()
            })
            .collect();

        for (d_idx, drv) in target_drives.iter().enumerate() {
            if ctx.is_cancelled().await {
                report.cancelled = true;
                break;
            }
            ctx.update_progress(
                self,
                format!("阶段 1 · 收回网盘「{}」匹配权限...", drv.drive_name),
                d_idx,
                Some(target_drives.len()),
            );
            self.cleanup_revoke_single_drive(
                &admin_acc,
                drv,
                &drive_targets,
                ge_trimmed,
                is_individual_sa_mode,
                req.dry_run,
                ctx,
                failure_tracker,
                report,
            )
            .await;
        }

        let stage_ok = report.errors.len() == errors_before;
        report.steps.push(SaProvisionStepLog {
            stage: "drive_revoke".into(),
            ok: stage_ok,
            message: if req.dry_run {
                format!(
                    "共享盘权限预览：共匹配 {} 条待收回权限",
                    report.drive_matched
                )
            } else {
                format!(
                    "共享盘权限收回完成：已移除 {} / {} 条权限",
                    report.drive_revoked, report.drive_matched
                )
            },
        });

        // Refresh drive role cache only if we are keeping the local SAs
        if !req.dry_run
            && !report.cancelled
            && report.drive_revoked > 0
            && !req.delete_local_sas
            && !target_sa_accounts.is_empty()
        {
            self.refresh_sa_drive_role_cache(
                &target_drives,
                target_sa_accounts,
                ctx.ctrl.map(|c| c.as_ref()),
            )
            .await?;
            if ctx.ctrl.is_some_and(|c| c.is_cancelled()) {
                report.cancelled = true;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_revoke_single_drive(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        drive_targets: &HashSet<String>,
        ge_trimmed: &str,
        is_individual_sa_mode: bool,
        dry_run: bool,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) {
        let perms = match self
            .gdrive
            .list_drive_permissions(admin_acc, &drv.drive_id)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                failure_tracker.block_all_accounts();
                report
                    .errors
                    .push(format!("获取网盘「{}」成员列表失败: {}", drv.drive_name, e));
                return;
            }
        };
        let matched = GoogleDriveHub::match_permissions_for_revoke(&perms, drive_targets);
        for perm in matched {
            if !self
                .cleanup_revoke_single_permission(
                    admin_acc,
                    drv,
                    perm,
                    ge_trimmed,
                    is_individual_sa_mode,
                    dry_run,
                    ctx,
                    failure_tracker,
                    report,
                )
                .await
            {
                break;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_revoke_single_permission(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        perm: DrivePermissionBrief,
        ge_trimmed: &str,
        is_individual_sa_mode: bool,
        dry_run: bool,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> bool {
        report.drive_matched += 1;
        if dry_run {
            report.drive_items.push(SaRevokeItem {
                drive_id: drv.drive_id.clone(),
                drive_name: drv.drive_name.clone(),
                permission_id: perm.id,
                perm_type: perm.perm_type,
                email: perm.email_address,
                role: perm.role,
                revoked: false,
                error: String::new(),
            });
            return true;
        }
        if ctx.is_cancelled().await {
            report.cancelled = true;
            return false;
        }
        match self
            .gdrive
            .delete_drive_permission(admin_acc, &drv.drive_id, &perm.id)
            .await
        {
            Ok(()) => {
                report.drive_revoked += 1;
                report.drive_items.push(SaRevokeItem {
                    drive_id: drv.drive_id.clone(),
                    drive_name: drv.drive_name.clone(),
                    permission_id: perm.id,
                    perm_type: perm.perm_type,
                    email: perm.email_address,
                    role: perm.role,
                    revoked: true,
                    error: String::new(),
                });
            }
            Err(e) => {
                let is_shared_group = !ge_trimmed.is_empty()
                    && !is_individual_sa_mode
                    && (perm.perm_type.eq_ignore_ascii_case("group")
                        || perm.email_address.trim().eq_ignore_ascii_case(ge_trimmed));
                if is_shared_group {
                    failure_tracker.block_all_accounts();
                } else {
                    failure_tracker.block_email(&perm.email_address);
                }
                let emsg = e.to_string();
                report.errors.push(format!(
                    "从「{}」收回 {} 失败: {}",
                    drv.drive_name, perm.email_address, emsg
                ));
                report.drive_items.push(SaRevokeItem {
                    drive_id: drv.drive_id.clone(),
                    drive_name: drv.drive_name.clone(),
                    permission_id: perm.id,
                    perm_type: perm.perm_type,
                    email: perm.email_address,
                    role: perm.role,
                    revoked: false,
                    error: emsg,
                });
            }
        }
        gentle_throttle_sleep(450, 150).await;
        true
    }

    // Stage 2: org group cleanup

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_stage_2_org_group(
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
            gentle_throttle_sleep(400, 150).await;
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
        match self.gdrive.org_delete_group(org_acc, ge_trimmed).await {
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

    // Stage 3: GCP cloud SA deletion

    async fn cleanup_stage_3_gcp_sas(
        &self,
        req: &SaCleanupReq,
        target_sa_accounts: &[GoogleAccount],
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> Result<()> {
        let errors_before = report.errors.len();
        let gcp_acc = self
            .db
            .get_account(req.gcp_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("阶段 3（GCP 云端 SA 清理）请选择 GCP 建号账号（角色 A）"))?;
        if target_sa_accounts.is_empty() {
            bail!("阶段 3（GCP 云端 SA 清理）未找到任何目标 Service Account");
        }

        let by_project =
            Self::group_user_managed_sas_by_project(target_sa_accounts, failure_tracker, report);
        let mut existing_by_project: HashMap<String, Result<HashSet<String>, String>> =
            HashMap::new();
        for pid in by_project.keys() {
            match self
                .gdrive
                .list_project_service_accounts(&gcp_acc, pid)
                .await
            {
                Ok(list) => {
                    existing_by_project.insert(
                        pid.clone(),
                        Ok(list.into_iter().map(|s| s.trim().to_lowercase()).collect()),
                    );
                }
                Err(e) => {
                    let emsg = e.to_string();
                    report
                        .errors
                        .push(format!("查询 GCP 项目 {} 内 SA 列表失败: {}", pid, emsg));
                    existing_by_project.insert(pid.clone(), Err(emsg));
                }
            }
        }

        let total_gcp_targets: usize = by_project.values().map(|v| v.len()).sum();
        let mut done_gcp = 0usize;
        for (pid, emails) in by_project {
            match existing_by_project.get(&pid) {
                Some(Ok(cloud_set)) => {
                    for em in emails {
                        let exists = cloud_set.contains(&em.to_lowercase());
                        if !self
                            .cleanup_delete_single_gcp_sa(
                                &gcp_acc,
                                &pid,
                                em,
                                exists,
                                req.dry_run,
                                total_gcp_targets,
                                &mut done_gcp,
                                ctx,
                                failure_tracker,
                                report,
                            )
                            .await
                        {
                            break;
                        }
                    }
                }
                Some(Err(list_err)) => {
                    for em in emails {
                        failure_tracker.block_email(&em);
                        report.gcp_sas.push(GcpSaCleanupItem {
                            project_id: pid.clone(),
                            sa_email: em,
                            exists_in_gcp: true,
                            deleted: false,
                            error: format!("查询项目 SA 列表失败，云端状态未知: {}", list_err),
                        });
                    }
                }
                None => {
                    for em in emails {
                        failure_tracker.block_email(&em);
                        report.gcp_sas.push(GcpSaCleanupItem {
                            project_id: pid.clone(),
                            sa_email: em,
                            exists_in_gcp: true,
                            deleted: false,
                            error: "未能获取项目 SA 列表，云端状态未知".into(),
                        });
                    }
                }
            }
            if report.cancelled {
                break;
            }
        }

        let stage_ok = report.errors.len() == errors_before;
        report.steps.push(SaProvisionStepLog {
            stage: "gcp_sa_delete".into(),
            ok: stage_ok,
            message: if req.dry_run {
                format!(
                    "GCP 云端 SA 预览：确认云端存在 {} 个待删除 SA（保留 GCP 项目本身不动）",
                    report.gcp_sas_matched
                )
            } else {
                format!(
                    "GCP 云端 SA 删除完成：已删除 {} / {} 个（GCP 项目本身已保留）",
                    report.gcp_sas_deleted, report.gcp_sas_matched
                )
            },
        });
        Ok(())
    }

    fn group_user_managed_sas_by_project(
        target_sa_accounts: &[GoogleAccount],
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> HashMap<String, Vec<String>> {
        let mut by_project: HashMap<String, Vec<String>> = HashMap::new();
        for acc in target_sa_accounts {
            let em = acc.email.trim().to_string();
            if !GoogleDriveHub::is_user_managed_sa_email(&em) {
                failure_tracker.block_email(&em);
                report.errors.push(format!(
                    "安全跳过非用户自建 SA（{}），避免误删 Google 系统账号",
                    em
                ));
                continue;
            }
            let pid = if !acc.sa_project_id.trim().is_empty() {
                acc.sa_project_id.trim().to_string()
            } else if let Some(inferred) = GoogleDriveHub::extract_gcp_project_from_sa_email(&em) {
                inferred
            } else {
                failure_tracker.block_email(&em);
                report
                    .errors
                    .push(format!("无法推断 SA {} 所属的 GCP 项目 ID，已跳过", em));
                continue;
            };
            by_project.entry(pid).or_default().push(em);
        }
        by_project
    }

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_delete_single_gcp_sa(
        &self,
        gcp_acc: &GoogleAccount,
        pid: &str,
        em: String,
        exists: bool,
        dry_run: bool,
        total_gcp_targets: usize,
        done_gcp: &mut usize,
        ctx: &CleanupJobCtx<'_>,
        failure_tracker: &mut CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> bool {
        if exists {
            report.gcp_sas_matched += 1;
        }
        if dry_run || !exists {
            report.gcp_sas.push(GcpSaCleanupItem {
                project_id: pid.to_string(),
                sa_email: em,
                exists_in_gcp: exists,
                deleted: false,
                error: if exists {
                    String::new()
                } else {
                    "云端已不存在（跳过）".into()
                },
            });
            return true;
        }

        if ctx.is_cancelled().await {
            report.cancelled = true;
            return false;
        }
        *done_gcp += 1;
        ctx.update_progress(
            self,
            format!(
                "阶段 3 · 删除 GCP 云端 SA ({}/{})：{}",
                *done_gcp, total_gcp_targets, em
            ),
            *done_gcp,
            Some(total_gcp_targets),
        );
        match self.gdrive.delete_service_account(gcp_acc, pid, &em).await {
            Ok(()) => {
                report.gcp_sas_deleted += 1;
                report.gcp_sas.push(GcpSaCleanupItem {
                    project_id: pid.to_string(),
                    sa_email: em,
                    exists_in_gcp: true,
                    deleted: true,
                    error: String::new(),
                });
            }
            Err(e) => {
                failure_tracker.block_email(&em);
                let emsg = e.to_string();
                report
                    .errors
                    .push(format!("删除 GCP SA {} 失败: {}", em, emsg));
                report.gcp_sas.push(GcpSaCleanupItem {
                    project_id: pid.to_string(),
                    sa_email: em,
                    exists_in_gcp: true,
                    deleted: false,
                    error: emsg,
                });
            }
        }
        gentle_throttle_sleep(450, 150).await;
        true
    }

    // Stage 4: local StrmFlow record cleanup

    async fn cleanup_stage_4_local_records(
        &self,
        req: &SaCleanupReq,
        pool_opt: Option<&AccountPool>,
        is_individual_sa_mode: bool,
        target_sa_accounts: &[GoogleAccount],
        failure_tracker: &CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> Result<()> {
        let (all_pools, all_drives) = self
            .db
            .run_blocking(|db| Ok((db.list_pools()?, db.list_drives()?)))
            .await?;
        let target_pid = req.pool_id.trim();

        let (retained_blocked, local_delete_failed) = if req.delete_local_sas {
            self.cleanup_local_sa_accounts(
                target_pid,
                req.dry_run,
                is_individual_sa_mode,
                target_sa_accounts,
                &all_pools,
                &all_drives,
                failure_tracker,
                report,
            )
            .await
        } else {
            (0, false)
        };

        let pool_blocked_by_upstream =
            failure_tracker.blocks_pool_deletion() || retained_blocked > 0;
        let mut pool_skipped_due_to_upstream = false;
        let mut pool_skipped_due_to_local_error = false;
        if req.delete_pool && pool_opt.is_some() && !is_individual_sa_mode {
            if pool_blocked_by_upstream {
                pool_skipped_due_to_upstream = true;
            } else if local_delete_failed {
                pool_skipped_due_to_local_error = true;
            } else {
                report.pool_will_delete = true;
                report.unbound_drives = all_drives
                    .iter()
                    .filter(|d| d.pool_id == target_pid)
                    .map(|d| d.drive_name.clone())
                    .collect();
            }
        }

        let mut pool_delete_failed = false;
        if !req.dry_run && report.pool_will_delete {
            match self.db.delete_pool(target_pid).await {
                Ok(()) => report.pool_deleted = true,
                Err(e) => {
                    pool_delete_failed = true;
                    report.errors.push(format!("删除本地号池失败: {}", e));
                }
            }
        }

        let skipped_due_to_upstream = retained_blocked > 0 || pool_skipped_due_to_upstream;
        let stage_ok = !local_delete_failed && !pool_delete_failed && !skipped_due_to_upstream;
        let skip_note = if skipped_due_to_upstream {
            format!(
                "（因前置云端清理失败，已保留 {} 个本地 SA{}）",
                retained_blocked,
                if pool_skipped_due_to_upstream {
                    "并跳过删除该号池"
                } else {
                    ""
                }
            )
        } else if pool_skipped_due_to_local_error {
            "（因删除本地 SA 失败，已跳过删除该号池）".to_string()
        } else {
            String::new()
        };

        report.steps.push(SaProvisionStepLog {
            stage: "local_cleanup".into(),
            ok: stage_ok,
            message: if req.dry_run {
                format!(
                    "本地清理预览：待删本地 SA {} 个{}（已自动跳过被其他号池或网盘主账号引用的记录）{}",
                    report.local_sas_matched,
                    if report.pool_will_delete {
                        " + 删除该号池"
                    } else {
                        ""
                    },
                    skip_note
                )
            } else {
                format!(
                    "本地清理完成：已删本地 SA {} 个{}{}",
                    report.local_sas_deleted,
                    if report.pool_deleted {
                        " + 已删除该号池"
                    } else {
                        ""
                    },
                    skip_note
                )
            },
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn cleanup_local_sa_accounts(
        &self,
        target_pid: &str,
        dry_run: bool,
        is_individual_sa_mode: bool,
        target_sa_accounts: &[GoogleAccount],
        all_pools: &[AccountPool],
        all_drives: &[DriveRecord],
        failure_tracker: &CleanupFailureTracker,
        report: &mut SaCleanupReport,
    ) -> (usize, bool) {
        let other_pool_members: HashSet<String> = all_pools
            .iter()
            .filter(|p| p.id != target_pid)
            .flat_map(|p| p.account_ids.iter().cloned())
            .collect();
        let primary_drive_accounts: HashSet<String> = all_drives
            .iter()
            .flat_map(|d| {
                let mut ids = vec![d.account_id.clone()];
                if !d.watch_account_id.trim().is_empty() {
                    ids.push(d.watch_account_id.clone());
                }
                ids
            })
            .collect();

        let mut targets: HashSet<String> = HashSet::new();
        let mut items: Vec<LocalSaCleanupItem> = Vec::with_capacity(target_sa_accounts.len());
        let mut retained_blocked = 0usize;
        for acc in target_sa_accounts {
            // When cleaning a whole pool, skip SAs shared with OTHER pools.
            // When the user explicitly selected individual SA account_ids (no pool_id),
            // delete them and cascade-unlink from all pools via cleanup_delete_accounts_tx.
            let shared = !is_individual_sa_mode && other_pool_members.contains(&acc.id);
            let is_primary = primary_drive_accounts.contains(&acc.id);
            let blocked = failure_tracker.is_email_blocked(&acc.email);
            if !shared && !is_primary && blocked {
                retained_blocked += 1;
            }
            let will_delete = !shared && !is_primary && !blocked;
            if will_delete {
                report.local_sas_matched += 1;
                targets.insert(acc.id.clone());
            }
            items.push(LocalSaCleanupItem {
                account_id: acc.id.clone(),
                name: acc.name.clone(),
                email: acc.email.clone(),
                shared_with_other_pools: shared,
                used_as_drive_primary: is_primary,
                will_delete,
                deleted: false,
            });
        }

        let mut db_failed = false;
        if !dry_run && !targets.is_empty() {
            match self
                .db
                .cleanup_delete_accounts_tx(&targets, false, false, "")
                .await
            {
                Ok(outcome) => {
                    for target in &outcome.cleared_watches {
                        if target.watch.channel_id.is_empty() || target.watch.resource_id.is_empty()
                        {
                            continue;
                        }
                        if let Some(acc) = target.account.as_ref() {
                            if let Err(err) = self
                                .gdrive
                                .stop_watch_channel_interactive(
                                    acc,
                                    &target.watch.channel_id,
                                    &target.watch.resource_id,
                                )
                                .await
                            {
                                tracing::warn!(
                                    drive_id = %target.drive_id,
                                    account_id = %acc.id,
                                    channel_id = %target.watch.channel_id,
                                    error = %err,
                                    "Best-effort remote watch channel teardown failed during SA cleanup"
                                );
                            }
                        }
                    }
                    let deleted_ids = outcome.deleted_accounts;
                    let deleted_set: HashSet<&str> =
                        deleted_ids.iter().map(String::as_str).collect();
                    for aid in &deleted_ids {
                        self.gdrive.invalidate_account_cache(aid);
                    }
                    report.local_sas_deleted += deleted_ids.len();
                    for item in &mut items {
                        if deleted_set.contains(item.account_id.as_str()) {
                            item.deleted = true;
                        }
                    }
                }
                Err(e) => {
                    db_failed = true;
                    report.errors.push(format!("批量删除本地 SA 失败: {}", e));
                }
            }
        }

        report.local_sas.extend(items);
        (retained_blocked, db_failed)
    }
}
