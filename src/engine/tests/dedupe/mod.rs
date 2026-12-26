mod bulk_reconcile;
mod cancellation;
mod catchup;
mod path_resolution;
mod policies;
mod scaling_and_heartbeat;
mod scoped;

use super::*;
use crate::models::*;
use std::sync::Arc;

pub(super) fn make_oauth_account(
    id: &str,
    name: &str,
    email: &str,
    read_only_lock: bool,
) -> GoogleAccount {
    super::make_test_oauth_account(id, name, email, read_only_lock)
}

pub(super) fn make_drive_record(
    drive_id: &str,
    account_id: &str,
    drive_name: &str,
    start_page_token: &str,
) -> DriveRecord {
    super::build_test_drive_record(drive_id, account_id, drive_name, start_page_token)
}

pub(super) fn make_dir_node(
    drive_id: &str,
    id: &str,
    parent_id: &str,
    name: &str,
    modified_time: i64,
) -> CloudNode {
    super::make_test_dir_node(drive_id, id, parent_id, name, modified_time)
}

pub(super) fn make_file_node(
    drive_id: &str,
    id: &str,
    parent_id: &str,
    name: &str,
    size: i64,
    md5: &str,
    modified_time: i64,
) -> CloudNode {
    super::make_test_file_node(drive_id, id, parent_id, name, size, md5, modified_time)
}

pub(super) fn make_dry_run_pool_config(
    read_accts: Vec<GoogleAccount>,
    strategy: PoolScheduleStrategy,
    cooldown: u64,
) -> crate::engine::dedupe::DedupePoolConfig {
    crate::engine::dedupe::DedupePoolConfig {
        read_accts: Arc::new(read_accts),
        read_pkey: String::new(),
        read_strat: strategy,
        read_cd: cooldown,
        write_accts: Arc::new(Vec::new()),
        write_pkey: String::new(),
        write_strat: strategy,
        write_cd: cooldown,
        eff_conc: 1,
    }
}
