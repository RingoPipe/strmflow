use super::SyncCoordinator;
use crate::gdrive::PoolCallCtx;
use crate::models::*;
use anyhow::Result;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct ResolvedReadPool {
    pub(super) accounts: Arc<Vec<GoogleAccount>>,
    pub(super) pool_key: String,
    pub(super) strategy: PoolScheduleStrategy,
    pub(super) cooldown_base_secs: u64,
}

impl SyncCoordinator {
    /// Resolves the active read account pool for a drive (falls back to `[primary_acc]`).
    pub async fn resolve_drive_read_pool(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
    ) -> (Vec<GoogleAccount>, String, PoolScheduleStrategy, usize, u64) {
        let pool_id = drive.pool_id.trim().to_string();
        if !pool_id.is_empty() {
            if let Ok(Some(resolved)) = self
                .db
                .run_blocking(move |db| {
                    let Some(pool) = db.get_pool(&pool_id)? else {
                        return Ok(None);
                    };
                    let mut accts_map = db
                        .get_accounts_by_ids(&pool.account_ids)
                        .unwrap_or_default();
                    let mut accts = Vec::with_capacity(accts_map.len());
                    let mut seen = HashSet::with_capacity(pool.account_ids.len());
                    for aid in &pool.account_ids {
                        if seen.insert(aid.as_str()) {
                            if let Some(a) = accts_map.remove(aid) {
                                if a.enabled {
                                    accts.push(a);
                                }
                            }
                        }
                    }
                    if accts.is_empty() {
                        Ok(None)
                    } else {
                        Ok(Some((
                            accts,
                            pool.id,
                            pool.strategy,
                            pool.max_concurrency.clamp(1, 16),
                            pool.cooldown_base_secs.max(5),
                        )))
                    }
                })
                .await
            {
                return resolved;
            }
        }
        (
            vec![primary_acc.clone()],
            format!("drive:{}", drive.drive_id),
            PoolScheduleStrategy::Failover,
            1,
            15,
        )
    }

    pub(super) async fn resolve_drive_read_pool_cached(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
    ) -> ResolvedReadPool {
        let (accts, pool_key, strategy, _max_concurrency, cooldown_base_secs) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        ResolvedReadPool {
            accounts: Arc::new(accts),
            pool_key,
            strategy,
            cooldown_base_secs,
        }
    }

    /// Checks whether `acc` is eligible for write operations on `drive_id`,
    /// combining `enabled`, `!read_only_lock`, and any cached Google Drive role probe.
    pub fn is_account_writable_for_drive(
        acc: &GoogleAccount,
        cached_role: Option<&AccountDriveRole>,
        require_trash_move: bool,
    ) -> bool {
        if !acc.enabled || acc.read_only_lock {
            return false;
        }
        if let Some(r) = cached_role {
            // Do not permanently block on transient probe network errors; block only definitive insufficient roles.
            if r.role != "error" {
                return if require_trash_move {
                    r.can_trash_move
                } else {
                    r.can_upload
                };
            }
        }
        true
    }

    /// Resolves writable accounts for a drive (for metadata upload or cloud dedupe).
    /// - If `explicit_pool_id` is non-empty, ONLY writable accounts in that pool are returned (no silent fallback).
    /// - Otherwise tries writable accounts in `drive.pool_id`, and falls back to `primary_acc` if writable.
    pub async fn resolve_drive_write_pool(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        explicit_pool_id: Option<&str>,
        require_trash_move: bool,
    ) -> (Vec<GoogleAccount>, String, PoolScheduleStrategy, u64) {
        let drive_id = drive.drive_id.clone();
        let drive_pool_id = drive.pool_id.trim().to_string();
        let primary_acc_owned = primary_acc.clone();
        let explicit_pid = explicit_pool_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        self.db
            .run_blocking(move |db| {
                let role_map = db
                    .list_account_drive_roles_for_drive(&drive_id)
                    .unwrap_or_default();

                let collect_pool = |pid: &str| -> Option<(
                    Vec<GoogleAccount>,
                    String,
                    PoolScheduleStrategy,
                    u64,
                )> {
                    let pool = db.get_pool(pid).ok()??;
                    let mut accts_map = db
                        .get_accounts_by_ids(&pool.account_ids)
                        .unwrap_or_default();
                    let mut accts = Vec::with_capacity(accts_map.len());
                    let mut seen = HashSet::with_capacity(pool.account_ids.len());
                    for aid in &pool.account_ids {
                        if seen.insert(aid.as_str()) {
                            if let Some(a) = accts_map.remove(aid) {
                                if Self::is_account_writable_for_drive(
                                    &a,
                                    role_map.get(&a.id),
                                    require_trash_move,
                                ) {
                                    accts.push(a);
                                }
                            }
                        }
                    }
                    Some((
                        accts,
                        format!("write:{}", pool.id),
                        pool.strategy,
                        pool.cooldown_base_secs.max(5),
                    ))
                };

                if let Some(pid) = explicit_pid.as_deref() {
                    if let Some(res) = collect_pool(pid) {
                        return Ok(res);
                    }
                    return Ok((
                        Vec::new(),
                        format!("write:{}", pid),
                        PoolScheduleStrategy::LeastInflight,
                        15,
                    ));
                }

                if !drive_pool_id.is_empty() {
                    if let Some((accts, key, strat, cd)) = collect_pool(&drive_pool_id) {
                        if !accts.is_empty() {
                            return Ok((accts, key, strat, cd));
                        }
                    }
                }

                if Self::is_account_writable_for_drive(
                    &primary_acc_owned,
                    role_map.get(&primary_acc_owned.id),
                    require_trash_move,
                ) {
                    Ok((
                        vec![primary_acc_owned],
                        format!("write:drive:{}", drive_id),
                        PoolScheduleStrategy::Failover,
                        15,
                    ))
                } else {
                    Ok((
                        Vec::new(),
                        format!("write:drive:{}", drive_id),
                        PoolScheduleStrategy::Failover,
                        15,
                    ))
                }
            })
            .await
            .unwrap_or_else(|_| {
                (
                    Vec::new(),
                    format!("write:drive:{}", drive.drive_id),
                    PoolScheduleStrategy::Failover,
                    15,
                )
            })
    }

    pub async fn download_cloud_file_bytes(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
    ) -> Result<Vec<u8>> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .pool()
            .download_file_bytes_pooled(&accts, &pkey, strat, cooldown, &drive.drive_id, file_id)
            .await
    }

    pub async fn download_cloud_file_to_path(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .pool()
            .download_file_to_path_pooled(
                PoolCallCtx {
                    candidates: &accts,
                    pool_key: &pkey,
                    strategy: strat,
                    cooldown_base_secs: cooldown,
                },
                &drive.drive_id,
                file_id,
                target,
            )
            .await
    }

    pub async fn download_cloud_file_stream(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_cloud_file_stream_range(drive, primary_acc, file_id, None)
            .await
    }

    pub async fn download_cloud_file_stream_range(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        file_id: &str,
        range_header: Option<&str>,
    ) -> Result<reqwest::Response> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .pool()
            .download_file_stream_pooled_range(
                PoolCallCtx {
                    candidates: &accts,
                    pool_key: &pkey,
                    strategy: strat,
                    cooldown_base_secs: cooldown,
                },
                &drive.drive_id,
                file_id,
                range_header,
            )
            .await
    }

    pub async fn list_live_folder_children_for_drive(
        &self,
        drive: &DriveRecord,
        primary_acc: &GoogleAccount,
        folder_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let (accts, pkey, strat, _conc, cooldown) =
            self.resolve_drive_read_pool(drive, primary_acc).await;
        self.gdrive
            .pool()
            .list_live_folder_children_pooled(
                PoolCallCtx {
                    candidates: &accts,
                    pool_key: &pkey,
                    strategy: strat,
                    cooldown_base_secs: cooldown,
                },
                &drive.drive_id,
                drive.is_team_drive,
                folder_id,
            )
            .await
    }
}
