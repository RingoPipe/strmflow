use crate::job_control::JobControl;
use crate::models::{
    DriveAdminCheckItem, DrivePermissionBrief, DriveRecord, GoogleAccount, SaProvisionRevokeReport,
    SaProvisionRevokeReq, SaProvisionRunReport, SaProvisionStepLog, SaRevokeItem,
};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::Semaphore;

pub(crate) struct DriveEntityGrant<'a> {
    pub(crate) drive_id: &'a str,
    pub(crate) drive_name: &'a str,
    pub(crate) perm_type: &'a str,
    pub(crate) email: &'a str,
    pub(crate) target_role: &'a str,
}

async fn acquire_probe_permit_cancellable(
    sem: &Arc<Semaphore>,
    control: Option<&JobControl>,
) -> Result<Option<tokio::sync::OwnedSemaphorePermit>> {
    let Some(ctrl) = control else {
        return Ok(Some(sem.clone().acquire_owned().await?));
    };
    loop {
        if ctrl.wait_if_paused_or_cancelled().await {
            return Ok(None);
        }
        let permit = tokio::select! {
            biased;
            _ = ctrl.cancelled() => return Ok(None),
            res = sem.clone().acquire_owned() => res?,
        };
        if ctrl.is_cancelled() {
            drop(permit);
            return Ok(None);
        }
        if ctrl.is_paused() {
            drop(permit);
            continue;
        }
        return Ok(Some(permit));
    }
}

impl SaProvisionService {
    /// Pre-checks Shared Drives with `admin_account_id`: verifies `canManageMembers`, `domainUsersOnly`,
    /// current member count (vs Google 600 cap), group count, direct SA count, and overlap with `candidate_emails`.
    pub async fn check_drives_for_sa_provision(
        &self,
        admin_account_id: &str,
        drive_ids: &[String],
        candidate_emails: &[String],
    ) -> Result<Vec<DriveAdminCheckItem>> {
        let admin_id_owned = admin_account_id.trim().to_string();
        let (acc, all_drives) = self
            .db
            .run_blocking(move |db| {
                let acc = db
                    .get_account(&admin_id_owned)?
                    .ok_or_else(|| anyhow!("共享盘管理员账号不存在"))?;
                let all_drives = db.list_drives()?;
                Ok((acc, all_drives))
            })
            .await?;
        let targets: Vec<DriveRecord> = if drive_ids.is_empty() {
            all_drives
                .into_iter()
                .filter(|d| d.is_team_drive && d.drive_id != "root")
                .collect()
        } else {
            let wanted: HashSet<&str> = drive_ids.iter().map(|s| s.trim()).collect();
            all_drives
                .into_iter()
                .filter(|d| wanted.contains(d.drive_id.as_str()))
                .collect()
        };

        let cand_lower: HashSet<String> = candidate_emails
            .iter()
            .map(|e| e.trim().to_lowercase())
            .filter(|e| !e.is_empty())
            .collect();

        let mut results = Vec::with_capacity(targets.len());
        for drv in targets {
            let item = self
                .check_single_drive_for_sa_provision(&acc, &drv, &cand_lower)
                .await;
            results.push(item);
        }
        Ok(results)
    }

    async fn check_single_drive_for_sa_provision(
        &self,
        acc: &GoogleAccount,
        drv: &DriveRecord,
        cand_lower: &HashSet<String>,
    ) -> DriveAdminCheckItem {
        let mut item = DriveAdminCheckItem {
            drive_id: drv.drive_id.clone(),
            drive_name: drv.drive_name.clone(),
            can_manage_members: false,
            domain_users_only: false,
            total_members: 0,
            group_members: 0,
            direct_sa_members: 0,
            remaining_slots: 600,
            already_present_count: 0,
            error: String::new(),
        };
        match self
            .gdrive
            .admin()
            .get_drive_admin_meta(acc, &drv.drive_id)
            .await
        {
            Ok((can_manage, domain_only)) => {
                item.can_manage_members = can_manage;
                item.domain_users_only = domain_only;
            }
            Err(e) => {
                item.error = format!("检测管理权限失败: {}", e);
                return item;
            }
        }
        match self
            .gdrive
            .admin()
            .list_drive_permissions(acc, &drv.drive_id)
            .await
        {
            Ok(perms) => {
                item.total_members = perms.len();
                item.group_members = perms
                    .iter()
                    .filter(|p| p.perm_type.eq_ignore_ascii_case("group"))
                    .count();
                item.direct_sa_members = perms
                    .iter()
                    .filter(|p| {
                        p.email_address
                            .to_ascii_lowercase()
                            .ends_with(".iam.gserviceaccount.com")
                    })
                    .count();
                item.remaining_slots = 600usize.saturating_sub(perms.len());
                if !cand_lower.is_empty() {
                    item.already_present_count = perms
                        .iter()
                        .filter(|p| cand_lower.contains(&p.email_address.trim().to_lowercase()))
                        .count();
                }
            }
            Err(e) => {
                item.error = format!("拉取成员列表失败: {}", e);
            }
        }
        item
    }

    pub(crate) async fn grant_or_update_drive_entity(
        &self,
        admin_acc: &GoogleAccount,
        grant: DriveEntityGrant<'_>,
        control: Option<&JobControl>,
        report: &mut SaProvisionRunReport,
    ) -> Result<()> {
        let DriveEntityGrant {
            drive_id,
            drive_name,
            perm_type,
            email,
            target_role,
        } = grant;
        let perms = self
            .gdrive
            .admin()
            .list_drive_permissions(admin_acc, drive_id)
            .await?;
        let email_low = email.trim().to_lowercase();
        let existing = perms
            .iter()
            .find(|p| p.email_address.trim().to_lowercase() == email_low);

        let Some(existing) = existing else {
            self.gdrive
                .admin()
                .create_drive_permission(admin_acc, drive_id, perm_type, email, target_role)
                .await?;
            report.drive_perms_created += 1;
            report.steps.push(SaProvisionStepLog {
                stage: "drive_grant".into(),
                ok: true,
                message: format!(
                    "网盘「{}」已授权 {} ({} / {})",
                    drive_name, email, perm_type, target_role
                ),
            });
            if gentle_throttle_sleep(1000, 300, control).await {
                report.cancelled = true;
            }
            return Ok(());
        };

        if existing.role.eq_ignore_ascii_case(target_role) {
            report.drive_perms_skipped += 1;
            report.steps.push(SaProvisionStepLog {
                stage: "drive_grant".into(),
                ok: true,
                message: format!(
                    "网盘「{}」已存在 {} ({})，跳过",
                    drive_name, email, existing.role
                ),
            });
            return Ok(());
        }

        self.gdrive
            .admin()
            .update_drive_permission(admin_acc, drive_id, &existing.id, target_role)
            .await?;
        report.drive_perms_updated += 1;
        report.steps.push(SaProvisionStepLog {
            stage: "drive_grant".into(),
            ok: true,
            message: format!(
                "网盘「{}」已将 {} 角色从 {} 更新为 {}",
                drive_name, email, existing.role, target_role
            ),
        });
        if gentle_throttle_sleep(900, 250, control).await {
            report.cancelled = true;
        }
        Ok(())
    }

    pub(crate) async fn refresh_sa_drive_role_cache(
        &self,
        target_drives: &[DriveRecord],
        target_accounts: &[GoogleAccount],
        control: Option<&JobControl>,
    ) -> Result<()> {
        let sem = Arc::new(Semaphore::new(12));
        let mut join_set = tokio::task::JoinSet::new();
        let mut cancelled = false;
        'outer: for drv in target_drives {
            for acc in target_accounts {
                let Some(permit) = acquire_probe_permit_cancellable(&sem, control).await? else {
                    cancelled = true;
                    break 'outer;
                };
                let hub = self.gdrive.clone();
                let acc_c = acc.clone();
                let did = drv.drive_id.clone();
                let is_td = drv.is_team_drive;
                join_set.spawn(async move {
                    let _p = permit;
                    hub.drive()
                        .probe_account_drive_role(&acc_c, &did, is_td)
                        .await
                });
            }
        }
        if cancelled {
            join_set.abort_all();
            return Ok(());
        }
        let mut roles = Vec::with_capacity(join_set.len());
        if let Some(ctrl) = control {
            loop {
                if ctrl.is_cancelled() {
                    join_set.abort_all();
                    return Ok(());
                }
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => {
                        join_set.abort_all();
                        return Ok(());
                    }
                    res = join_set.join_next() => {
                        let Some(res) = res else {
                            break;
                        };
                        if let Ok(role) = res {
                            roles.push(role);
                        }
                    }
                }
            }
        } else {
            while let Some(res) = join_set.join_next().await {
                if let Ok(role) = res {
                    roles.push(role);
                }
            }
        }
        if !roles.is_empty() {
            let _ = self.db.upsert_account_drive_roles_batch(&roles).await;
        }
        Ok(())
    }

    /// Preview (`dry_run: true`) or execute (`dry_run: false`) revocation of ONLY the target pool SAs
    /// and/or explicit `group_email` from the selected Shared Drives. Never touches personal Gmail managers.
    pub async fn revoke_sa_drive_permissions(
        &self,
        req: &SaProvisionRevokeReq,
    ) -> Result<SaProvisionRevokeReport> {
        let admin_acc = self
            .db
            .get_account(req.drive_admin_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("请选择共享盘管理员账号"))?;
        if !req.dry_run && admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }
        if req.drive_ids.is_empty() {
            bail!("请至少选择 1 个目标共享盘");
        }

        let (target_emails, target_sa_accounts) = self.resolve_revoke_targets(req).await?;
        if target_emails.is_empty() {
            bail!("未找到任何待收回的 SA 邮箱或群组邮箱");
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

        let mut report = SaProvisionRevokeReport {
            dry_run: req.dry_run,
            ..Default::default()
        };

        for drv in &target_drives {
            self.revoke_permissions_on_drive(
                &admin_acc,
                drv,
                &target_emails,
                req.dry_run,
                &mut report,
            )
            .await;
        }

        // Refresh cached drive roles after live revocation
        if !req.dry_run && report.revoked > 0 && !target_sa_accounts.is_empty() {
            self.refresh_sa_drive_role_cache(&target_drives, &target_sa_accounts, None)
                .await?;
        }

        if !req.dry_run {
            self.emit_log(
                if report.errors.is_empty() {
                    "SUCCESS"
                } else {
                    "WARN"
                },
                "AutoSA",
                format!(
                    "已从共享盘收回 {} 条匹配权限（总匹配 {} 条，错误 {} 条）",
                    report.revoked,
                    report.matched,
                    report.errors.len()
                ),
            );
        }

        Ok(report)
    }

    async fn resolve_revoke_targets(
        &self,
        req: &SaProvisionRevokeReq,
    ) -> Result<(HashSet<String>, Vec<GoogleAccount>)> {
        let group_email = req.group_email.trim().to_lowercase();
        let pool_id = req.pool_id.trim().to_string();
        let initial_acc_ids = req.account_ids.clone();
        self.db
            .run_blocking(move |db| {
                let mut target_emails: HashSet<String> = HashSet::new();
                let mut target_sa_accounts: Vec<GoogleAccount> = Vec::new();
                if !group_email.is_empty() {
                    target_emails.insert(group_email);
                }

                let mut acc_ids: Vec<String> = initial_acc_ids;
                if !pool_id.is_empty() {
                    if let Some(pool) = db.get_pool(&pool_id)? {
                        for aid in pool.account_ids {
                            if !acc_ids.contains(&aid) {
                                acc_ids.push(aid);
                            }
                        }
                    }
                }
                for aid in &acc_ids {
                    if let Some(acc) = db.get_account(aid.trim())? {
                        // Safety guard: strictly match Service Accounts from pools/ids, never personal Gmail owners
                        if acc.is_service_account() && !acc.email.trim().is_empty() {
                            target_emails.insert(acc.email.trim().to_lowercase());
                            target_sa_accounts.push(acc);
                        }
                    }
                }
                Ok((target_emails, target_sa_accounts))
            })
            .await
    }

    async fn revoke_permissions_on_drive(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        target_emails: &HashSet<String>,
        dry_run: bool,
        report: &mut SaProvisionRevokeReport,
    ) {
        let perms = match self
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
                return;
            }
        };
        let matched = crate::gdrive::match_permissions_for_revoke(&perms, target_emails);
        for p in matched {
            self.revoke_single_permission(admin_acc, drv, p, dry_run, report)
                .await;
        }
    }

    async fn revoke_single_permission(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        perm: DrivePermissionBrief,
        dry_run: bool,
        report: &mut SaProvisionRevokeReport,
    ) {
        report.matched += 1;
        if dry_run {
            report.items.push(SaRevokeItem {
                drive_id: drv.drive_id.clone(),
                drive_name: drv.drive_name.clone(),
                permission_id: perm.id,
                perm_type: perm.perm_type,
                email: perm.email_address,
                role: perm.role,
                revoked: false,
                error: String::new(),
            });
            return;
        }

        match self
            .gdrive
            .admin()
            .delete_drive_permission(admin_acc, &drv.drive_id, &perm.id)
            .await
        {
            Ok(()) => {
                report.revoked += 1;
                report.items.push(SaRevokeItem {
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
                let emsg = e.to_string();
                report.errors.push(format!(
                    "从「{}」收回 {} 失败: {}",
                    drv.drive_name, perm.email_address, emsg
                ));
                report.items.push(SaRevokeItem {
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
        gentle_throttle_sleep(750, 200, None).await;
    }
}

#[cfg(test)]
mod drop_cancel_tests {
    use super::*;
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::GoogleAuthType;
    use axum::{routing::get, Json, Router};
    use chrono::Utc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn test_refresh_sa_drive_role_cache_drop_without_control_aborts_probes() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_c = Arc::clone(&hits);
        let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(0usize);
        let (release_tx, release_rx) = tokio::sync::watch::channel(false);

        let app = Router::new().route(
            "/drive/v3/drives/:drive_id",
            get(move || {
                let hits = Arc::clone(&hits_c);
                let entered = entered_tx.clone();
                let mut rel = release_rx.clone();
                async move {
                    let count = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = entered.send(count);
                    let _ = rel.wait_for(|&v| v).await;
                    Json(serde_json::json!({
                        "id": "drv_sa_drop",
                        "name": "SA Drop Drive",
                        "capabilities": { "canListChildren": true }
                    }))
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("sa_role_cache_drop.db")).unwrap();
        let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();

        let account_count = 20usize;
        let mut accounts = Vec::with_capacity(account_count);
        for i in 0..account_count {
            let acc_id = format!("sa-perm-drop-{}", i);
            let acc = GoogleAccount {
                id: acc_id.clone(),
                name: format!("SA Perm {}", i),
                email: format!("sa-perm-{}@demo.iam.gserviceaccount.com", i),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: String::new(),
                sa_project_id: "proj-perm".into(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: Some(500.0),
                enabled: true,
                read_only_lock: true,
                created_at: Utc::now(),
            };
            gdrive.seed_test_access_token(&acc_id, "tok-perm-drop");
            accounts.push(acc);
        }

        let drives = vec![DriveRecord {
            drive_id: "drv_sa_drop".into(),
            account_id: "sa-perm-drop-0".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "SA Drop Drive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        }];

        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap())
            .with_disk_logging_disabled();
        let svc = SaProvisionService::from_coordinator(&coord);

        {
            let fut = svc.refresh_sa_drive_role_cache(&drives, &accounts, None);
            tokio::pin!(fut);
            tokio::select! {
                _ = &mut fut => panic!("refresh_sa_drive_role_cache should wait on release gate"),
                res = entered_rx.wait_for(|&n| n >= 1) => {
                    res.unwrap();
                }
            }
        }

        release_tx.send(true).unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        let hits_after_drop = hits.load(Ordering::SeqCst);
        assert!(
            hits_after_drop < account_count,
            "dropping refresh_sa_drive_role_cache with control: None must abort remaining probes, got {}/{}",
            hits_after_drop,
            account_count
        );
        assert!(
            db.list_account_drive_roles().await.unwrap().is_empty(),
            "dropped role cache refresh must not persist partial roles"
        );

        srv.abort();
        coord.shutdown_log_writer().await;
    }
}
