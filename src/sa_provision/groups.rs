use crate::models::{DriveRecord, GcpProjectBrief, GoogleAccount, OrgGroupBrief};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::{BTreeMap, HashSet};

impl SaProvisionService {
    /// Lists active GCP projects for `gcp_account_id`. If `inspect_project_id` is given (or if there is <= 3 projects),
    /// enriches with `existing_sa_count` and `drive_api_enabled` so the UI can render anti-abuse warnings upfront.
    pub async fn list_gcp_projects_with_stats(
        &self,
        gcp_account_id: &str,
        inspect_project_id: Option<&str>,
    ) -> Result<Vec<GcpProjectBrief>> {
        let acc = self
            .db
            .get_account(gcp_account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("GCP 建号账号不存在"))?;
        if acc.is_service_account() {
            bail!("GCP 建号账号必须为人类 OAuth 账号（授权模式需含 GCP SA 自动签发权限）");
        }
        let mut projects = self.gdrive.admin().list_gcp_projects(&acc).await?;
        let target_pid = inspect_project_id
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());
        let auto_inspect_all = projects.len() <= 3;

        for p in &mut projects {
            let should_inspect = match target_pid {
                Some(pid) => p.project_id == pid,
                None => auto_inspect_all,
            };
            if !should_inspect {
                continue;
            }
            if let Ok(sas) = self
                .gdrive
                .admin()
                .list_project_service_accounts(&acc, &p.project_id)
                .await
            {
                p.existing_sa_count = Some(sas.len());
            }
            if let Ok(enabled) = self
                .gdrive
                .admin()
                .is_gcp_service_enabled(&acc, &p.project_id, "drive.googleapis.com")
                .await
            {
                p.drive_api_enabled = Some(enabled);
            }
        }
        Ok(projects)
    }

    /// Lists Cloud Identity / Google Workspace groups under the admin account's custom domain.
    pub async fn list_org_groups_for_account(
        &self,
        account_id: &str,
    ) -> Result<Vec<OrgGroupBrief>> {
        let acc = self
            .db
            .get_account(account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("请选择域名群组管理员账号"))?;
        let domain = acc
            .email
            .trim()
            .split_once('@')
            .map(|(_, d)| d.trim().to_lowercase())
            .filter(|d| !d.is_empty() && d != "gmail.com" && d != "googlemail.com")
            .unwrap_or_default();
        self.gdrive.admin().org_list_groups(&acc, &domain).await
    }

    /// Saves a free `@googlegroups.com` email into local KV history (most-recent-first, max 30).
    pub async fn record_free_group_history(&self, email: &str) -> Result<()> {
        let norm = email.trim().to_ascii_lowercase();
        if !crate::gdrive::is_free_google_group_email(&norm) {
            return Ok(());
        }
        let mut items = self.list_free_group_history().await?;
        items.retain(|x| !x.eq_ignore_ascii_case(&norm));
        items.insert(0, norm);
        items.truncate(30);
        let raw = serde_json::to_string(&items)?;
        self.db.set_kv("free_group_history", &raw).await
    }

    pub async fn list_free_group_history(&self) -> Result<Vec<String>> {
        let Some(raw) = self.db.get_kv("free_group_history").await? else {
            return Ok(Vec::new());
        };
        let list: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
        Ok(list
            .into_iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| crate::gdrive::is_free_google_group_email(s))
            .collect())
    }

    async fn collect_free_groups_from_drive(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        by_email: &mut BTreeMap<String, (Vec<String>, bool)>,
    ) {
        let Ok(perms) = self
            .gdrive
            .admin()
            .list_drive_permissions(admin_acc, &drv.drive_id)
            .await
        else {
            return;
        };
        for p in perms {
            let em = p.email_address.trim().to_ascii_lowercase();
            if !p.perm_type.eq_ignore_ascii_case("group")
                || !crate::gdrive::is_free_google_group_email(&em)
            {
                continue;
            }
            let entry = by_email
                .entry(em.clone())
                .or_insert_with(|| (Vec::new(), false));
            if !entry.0.contains(&drv.drive_name) {
                entry.0.push(drv.drive_name.clone());
            }
            let _ = self.record_free_group_history(&em).await;
        }
    }

    /// Discovers existing free `@googlegroups.com` groups by combining local KV history with
    /// optional Shared Drive `permissions.list` reverse-lookup (when `drive_admin_account_id` is provided).
    pub async fn list_free_groups_for_account(
        &self,
        drive_admin_account_id: Option<&str>,
    ) -> Result<Vec<serde_json::Value>> {
        let mut by_email: BTreeMap<String, (Vec<String>, bool)> = BTreeMap::new();
        for email in self.list_free_group_history().await? {
            by_email.entry(email).or_insert_with(|| (Vec::new(), true));
        }

        if let Some(admin_id) = drive_admin_account_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let admin_id_owned = admin_id.to_string();
            if let Some((admin_acc, drives)) = self
                .db
                .run_blocking(move |db| {
                    let Some(admin_acc) = db.get_account(&admin_id_owned)? else {
                        return Ok(None);
                    };
                    let drives = db.list_drives()?;
                    Ok(Some((admin_acc, drives)))
                })
                .await?
            {
                for drv in drives.into_iter().filter(|d| d.is_team_drive) {
                    self.collect_free_groups_from_drive(&admin_acc, &drv, &mut by_email)
                        .await;
                }
            }
        }

        let mut out: Vec<serde_json::Value> = by_email
            .into_iter()
            .map(|(email, (drive_names, from_history))| {
                let manage_url = crate::gdrive::free_google_group_manage_url(&email);
                let source = if !drive_names.is_empty() {
                    "drive_permissions"
                } else if from_history {
                    "local_history"
                } else {
                    "unknown"
                };
                serde_json::json!({
                    "email": email,
                    "drive_names": drive_names,
                    "source": source,
                    "manage_url": manage_url,
                })
            })
            .collect();
        // Sort drive-discovered groups first (most drives first), then alphabetically
        out.sort_by(|a, b| {
            let la = a["drive_names"].as_array().map(|v| v.len()).unwrap_or(0);
            let lb = b["drive_names"].as_array().map(|v| v.len()).unwrap_or(0);
            lb.cmp(&la).then_with(|| {
                a["email"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(b["email"].as_str().unwrap_or(""))
            })
        });
        Ok(out)
    }

    /// Deletes a pool locally, optionally also deleting its exclusively-owned local SA accounts
    /// (never deletes OAuth accounts, SAs shared with other pools, or primary drive accounts).
    pub async fn delete_pool_with_options(
        &self,
        pool_id: &str,
        delete_sa_members: bool,
    ) -> Result<(usize, Vec<String>)> {
        let pid = pool_id.trim().to_string();
        let (pool, all_pools, all_drives) = self
            .db
            .run_blocking(move |db| {
                let pool = db
                    .get_pool(&pid)?
                    .ok_or_else(|| anyhow!("号池 '{}' 不存在", pid))?;
                let all_pools = db.list_pools()?;
                let all_drives = db.list_drives()?;
                Ok((pool, all_pools, all_drives))
            })
            .await?;
        let pid = pool_id.trim();

        let unbound_drives: Vec<String> = all_drives
            .iter()
            .filter(|d| d.pool_id == pid)
            .map(|d| d.drive_name.clone())
            .collect();

        let deleted_sas = if delete_sa_members {
            self.delete_exclusive_pool_sas(pid, &pool.account_ids, &all_pools, &all_drives)
                .await?
        } else {
            0
        };

        self.db.delete_pool(pid).await?;
        self.emit_log(
            "INFO",
            "AccountPool",
            format!(
                "已删除号池 '{}'（同步清理本地 SA {} 个，解绑网盘 {} 个）",
                pool.name,
                deleted_sas,
                unbound_drives.len()
            ),
        );
        Ok((deleted_sas, unbound_drives))
    }

    async fn delete_exclusive_pool_sas(
        &self,
        pid: &str,
        account_ids: &[String],
        all_pools: &[crate::models::AccountPool],
        all_drives: &[DriveRecord],
    ) -> Result<usize> {
        let other_pool_members: HashSet<String> = all_pools
            .iter()
            .filter(|p| p.id != pid)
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

        let candidate_ids: Vec<String> = account_ids
            .iter()
            .filter(|aid| {
                !other_pool_members.contains(*aid) && !primary_drive_accounts.contains(*aid)
            })
            .cloned()
            .collect();
        if candidate_ids.is_empty() {
            return Ok(0);
        }

        let acc_map = self.db.get_accounts_by_ids(&candidate_ids).await?;
        let targets: HashSet<String> = acc_map
            .into_iter()
            .filter(|(_, acc)| acc.is_service_account())
            .map(|(id, _)| id)
            .collect();
        if targets.is_empty() {
            return Ok(0);
        }

        let outcome = self
            .db
            .cleanup_delete_accounts_tx(&targets, false, false, "")
            .await?;
        for target in &outcome.cleared_watches {
            if target.watch.channel_id.is_empty() || target.watch.resource_id.is_empty() {
                continue;
            }
            if let Some(acc) = target.account.as_ref() {
                if let Err(err) = self
                    .gdrive
                    .drive()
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
                        "Best-effort remote watch channel teardown failed during pool deletion"
                    );
                }
            }
        }
        let deleted_ids = outcome.deleted_accounts;
        for aid in &deleted_ids {
            self.gdrive.invalidate_account_cache(aid);
        }
        Ok(deleted_ids.len())
    }
}
