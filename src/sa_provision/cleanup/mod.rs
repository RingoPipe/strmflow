mod drive_revoke;
mod gcp_iam;
mod local_records;
mod org_group;

use crate::job_control::JobControl;
use crate::models::{AccountPool, GoogleAccount, SaCleanupReport, SaCleanupReq};
use crate::sa_provision::{SaProvisionJobGuard, SaProvisionService};
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

struct CleanupJobCtx<'a> {
    job_id: &'a str,
    ctrl: Option<&'a Arc<JobControl>>,
}

struct CleanupTargets<'a> {
    ge_trimmed: &'a str,
    is_free_group: bool,
    is_individual_sa_mode: bool,
    accounts: &'a [GoogleAccount],
    emails_lower: &'a HashSet<String>,
}

struct CleanupRunOutput<'a> {
    failure_tracker: &'a mut CleanupFailureTracker,
    report: &'a mut SaCleanupReport,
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
    /// - Revoke Shared Drive permissions (direct SAs and/or group email — works for free `@googlegroups.com` too)
    /// - Remove SAs from Cloud Identity / Workspace org group (and optionally delete the org group itself)
    /// - Delete user-managed Service Accounts in GCP IAM (NEVER deletes GCP projects or default system SAs)
    /// - Delete StrmFlow local SA records and/or the pool itself (safely skipping SAs shared elsewhere)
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
            !ge_trimmed.is_empty() && crate::gdrive::is_free_google_group_email(&ge_trimmed);
        if is_free_group {
            let _ = self.record_free_group_history(&ge_trimmed).await;
        }

        let mut report = SaCleanupReport {
            dry_run: req.dry_run,
            is_free_google_group: is_free_group,
            free_group_manage_url: if is_free_group {
                crate::gdrive::free_google_group_manage_url(&ge_trimmed)
            } else {
                String::new()
            },
            org_group_email: ge_trimmed.clone(),
            ..Default::default()
        };

        let is_individual_sa_mode = req.pool_id.trim().is_empty() && !req.account_ids.is_empty();
        let (pool_opt, target_sa_accounts, target_sa_emails_lower) =
            self.resolve_cleanup_targets(req).await?;

        let job_guard = self.begin_cleanup_job(req, pool_opt.as_ref());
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
        let targets = CleanupTargets {
            ge_trimmed: &ge_trimmed,
            is_free_group,
            is_individual_sa_mode,
            accounts: &target_sa_accounts,
            emails_lower: &target_sa_emails_lower,
        };
        {
            let mut out = CleanupRunOutput {
                failure_tracker: &mut failure_tracker,
                report: &mut report,
            };

            // Shared Drive permission revocation
            if req.revoke_drive_permissions {
                self.cleanup_stage_1_revoke_drives(req, &targets, &ctx, &mut out)
                    .await?;
            }

            // Org group cleanup
            let effective_delete_org_group = req.delete_org_group && !is_individual_sa_mode;
            if !out.report.cancelled && (req.remove_from_org_group || effective_delete_org_group) {
                self.cleanup_stage_2_org_group(req, &targets, &ctx, &mut out)
                    .await?;
            }

            // GCP cloud SA deletion (keeps GCP project)
            if !out.report.cancelled && req.delete_gcp_sas {
                self.cleanup_stage_3_gcp_sas(req, &target_sa_accounts, &ctx, &mut out)
                    .await?;
            }
        }

        // Local StrmFlow record cleanup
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

        self.finalize_cleanup_report(req.dry_run, t0, &mut report);
        Ok(report)
    }

    fn begin_cleanup_job(
        &self,
        req: &SaCleanupReq,
        pool_opt: Option<&AccountPool>,
    ) -> Option<SaProvisionJobGuard> {
        if req.dry_run {
            return None;
        }
        let target_label = pool_opt
            .map(|p| p.name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "SA 清理任务".to_string());
        let target_id = if req.pool_id.trim().is_empty() {
            "sa-cleanup"
        } else {
            req.pool_id.trim()
        };
        Some(self.begin_job(
            "sa_cleanup",
            target_id,
            &target_label,
            "全链路清理 SA / 授权 / 群组",
            "正在按序安全清理选中目标...",
        ))
    }

    fn finalize_cleanup_report(&self, dry_run: bool, t0: Instant, report: &mut SaCleanupReport) {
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

        if !dry_run {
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
}
