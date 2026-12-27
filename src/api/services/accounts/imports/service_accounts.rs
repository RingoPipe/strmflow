use super::sa_prepare::{build_sa_import_items, validate_sa_private_keys_blocking};
use crate::api::services::{bad_request_service_err, internal_service_err, ServiceError};
use crate::engine::SyncCoordinator;

const MAX_IMPORT_SERVICE_ACCOUNTS: usize = 2_000;

pub(in crate::api) struct ImportServiceAccountsInput {
    pub sa_json_text: String,
    pub name_prefix: String,
    pub read_only_lock: bool,
    pub qps_limit: Option<f64>,
    pub pool_id: String,
    pub new_pool_name: String,
}

pub(in crate::api) struct ImportServiceAccountsOutcome {
    pub created: usize,
    pub updated: usize,
    pub account_ids: Vec<String>,
    pub pool_id: Option<String>,
}

pub(in crate::api) async fn import_service_accounts_service(
    coord: &SyncCoordinator,
    input: ImportServiceAccountsInput,
) -> Result<ImportServiceAccountsOutcome, ServiceError> {
    if coord.is_shutting_down() {
        return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
    }
    let parsed = crate::gdrive::parse_service_account_jsons(&input.sa_json_text)
        .map_err(bad_request_service_err)?;
    if parsed.len() > MAX_IMPORT_SERVICE_ACCOUNTS {
        return Err(ServiceError::BadRequest(format!(
            "单次最多导入 {} 个 Service Account",
            MAX_IMPORT_SERVICE_ACCOUNTS
        )));
    }
    for item in &parsed {
        crate::models::validate_google_token_uri(&item.token_uri)
            .map_err(ServiceError::BadRequest)?;
    }

    let prefix = input.name_prefix.trim();
    let qps_limit = input.qps_limit.filter(|q| q.is_finite() && *q > 0.0);
    let items = build_sa_import_items(&parsed, prefix, qps_limit, input.read_only_lock);

    // Validate every PKCS#8 private key on the blocking pool before writing anything to SQLite.
    let items = validate_sa_private_keys_blocking(items, Some(coord.shutdown_rx())).await?;
    if coord.is_shutting_down() {
        return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
    }

    let pool_id = input.pool_id.trim().to_string();
    let new_pool_name = input.new_pool_name.trim().to_string();
    let (created, updated, account_ids, attached_pool_id) = coord
        .db
        .run_blocking_write(move |db| {
            db.import_service_accounts_tx(&items, &pool_id, &new_pool_name)
        })
        .await
        .map_err(internal_service_err)?;

    for aid in &account_ids {
        coord.gdrive.invalidate_account_cache(aid);
    }

    coord.emit_log(
        "SUCCESS",
        "Account",
        format!(
            "批量导入 Service Account 完成：新增 {}，更新 {}",
            created, updated
        ),
    );
    Ok(ImportServiceAccountsOutcome {
        created,
        updated,
        account_ids,
        pool_id: attached_pool_id,
    })
}
