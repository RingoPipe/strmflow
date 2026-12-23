use super::super::SyncCoordinator;
use super::resolve::collect_ordered_pool_accounts;
use crate::models::*;

impl SyncCoordinator {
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
                    let accts_map = db
                        .get_accounts_by_ids(&pool.account_ids)
                        .unwrap_or_default();
                    let accts = collect_ordered_pool_accounts(&pool.account_ids, accts_map, |a| {
                        Self::is_account_writable_for_drive(
                            a,
                            role_map.get(&a.id),
                            require_trash_move,
                        )
                    });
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
}
