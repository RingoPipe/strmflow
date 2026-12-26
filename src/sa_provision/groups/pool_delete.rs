use crate::db::ClearedWatchTarget;
use crate::models::{AccountPool, DriveRecord};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, Result};
use std::collections::HashSet;

fn collect_exclusive_pool_candidate_ids(
    pool_id: &str,
    account_ids: &[String],
    all_pools: &[AccountPool],
    all_drives: &[DriveRecord],
) -> Vec<String> {
    let other_pool_members: HashSet<&str> = all_pools
        .iter()
        .filter(|p| p.id != pool_id)
        .flat_map(|p| p.account_ids.iter().map(String::as_str))
        .collect();
    let primary_drive_accounts: HashSet<&str> = all_drives
        .iter()
        .flat_map(|d| {
            let watch =
                (!d.watch_account_id.trim().is_empty()).then_some(d.watch_account_id.as_str());
            std::iter::once(d.account_id.as_str()).chain(watch)
        })
        .collect();

    account_ids
        .iter()
        .filter(|aid| {
            !other_pool_members.contains(aid.as_str())
                && !primary_drive_accounts.contains(aid.as_str())
        })
        .cloned()
        .collect()
}

impl SaProvisionService {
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
            let candidate_ids = collect_exclusive_pool_candidate_ids(
                pid,
                &pool.account_ids,
                &all_pools,
                &all_drives,
            );
            self.delete_exclusive_pool_sas(&candidate_ids).await?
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

    async fn delete_exclusive_pool_sas(&self, candidate_ids: &[String]) -> Result<usize> {
        if candidate_ids.is_empty() {
            return Ok(0);
        }

        let acc_map = self.db.get_accounts_by_ids(candidate_ids).await?;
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
        self.teardown_cleared_watches(&outcome.cleared_watches)
            .await;

        let deleted_ids = outcome.deleted_accounts;
        for aid in &deleted_ids {
            self.gdrive.invalidate_account_cache(aid);
        }
        Ok(deleted_ids.len())
    }

    async fn teardown_cleared_watches(&self, cleared_watches: &[ClearedWatchTarget]) {
        for target in cleared_watches {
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
                        error = %crate::sa_provision::helpers::sanitize_error_for_log(&err.to_string()),
                        "Best-effort remote watch channel teardown failed during pool deletion"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::collect_exclusive_pool_candidate_ids;
    use crate::models::{AccountPool, DriveRecord, PoolScheduleStrategy};
    use chrono::Utc;

    fn sample_pool(id: &str, account_ids: Vec<&str>) -> AccountPool {
        AccountPool {
            id: id.to_string(),
            name: id.to_string(),
            description: String::new(),
            account_ids: account_ids.into_iter().map(str::to_string).collect(),
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        }
    }

    fn sample_drive(account_id: &str, watch_account_id: &str) -> DriveRecord {
        DriveRecord {
            drive_id: "drv-1".to_string(),
            account_id: account_id.to_string(),
            watch_account_id: watch_account_id.to_string(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Demo".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        }
    }

    #[test]
    fn collect_exclusive_pool_candidate_ids_excludes_shared_and_drive_bound_accounts() {
        let all_pools = vec![
            sample_pool(
                "pool-1",
                vec!["sa-exclusive", "sa-shared", "sa-primary", "sa-watch"],
            ),
            sample_pool("pool-2", vec!["sa-shared"]),
        ];
        let all_drives = vec![sample_drive("sa-primary", "sa-watch")];

        let candidates = collect_exclusive_pool_candidate_ids(
            "pool-1",
            &all_pools[0].account_ids,
            &all_pools,
            &all_drives,
        );
        assert_eq!(candidates, vec!["sa-exclusive".to_string()]);
    }
}
