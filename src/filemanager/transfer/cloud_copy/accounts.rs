use crate::engine::SyncCoordinator;
use crate::models::GoogleAccount;
use anyhow::Result;
use std::collections::HashMap;

pub(in super::super) fn filter_accounts_by_source_roles(
    w_accts: &[GoogleAccount],
    src_role_map: &HashMap<String, crate::models::AccountDriveRole>,
) -> Vec<GoogleAccount> {
    w_accts
        .iter()
        .filter(|acc| match src_role_map.get(&acc.id) {
            Some(r) if r.role != "error" => r.can_read,
            _ => true,
        })
        .cloned()
        .collect()
}

pub(super) async fn filter_cross_drive_copy_accounts(
    coord: &SyncCoordinator,
    src_drive_id: &str,
    dst_drive_id: &str,
    w_accts: &[GoogleAccount],
) -> Result<Vec<GoogleAccount>> {
    if src_drive_id == dst_drive_id {
        return Ok(w_accts.to_vec());
    }
    // For cross-drive copies, filter file-copy candidates by cached source-drive read roles
    // (allowing unprobed accounts or transient probe errors, blocking definitive !can_read roles).
    let src_role_map = coord
        .db
        .list_account_drive_roles_for_drive(src_drive_id)
        .await?;
    Ok(filter_accounts_by_source_roles(w_accts, &src_role_map))
}
