use super::{
    validate_drive_text, validate_optional_identifier, MAX_DRIVE_IDENTIFIER_CHARS,
    MAX_IMPORT_PATH_CHARS,
};
use crate::api::services::drives::{import_existing_sqlite_tree_service, ImportSqliteTreeInput};
use crate::api::{bad_request_err, err_resp, service_err, ApiResult, ApiState};
use axum::{extract::State, http::StatusCode, Json};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

#[derive(Deserialize)]
pub(super) struct ImportBenchDbReq {
    pub sqlite_path: String,
    pub account_id: String,
}

pub(super) async fn import_existing_sqlite_tree(
    State(st): State<ApiState>,
    Json(req): Json<ImportBenchDbReq>,
) -> ApiResult<serde_json::Value> {
    import_existing_sqlite_tree_impl(
        &st,
        req,
        crate::filemanager::BLOCKING_FS_BULK_TIMEOUT,
        #[cfg(test)]
        None,
    )
    .await
}

pub(super) async fn import_existing_sqlite_tree_impl(
    st: &ApiState,
    req: ImportBenchDbReq,
    fs_timeout: Duration,
    #[cfg(test)] on_sqlite_scan: Option<Box<dyn FnOnce() + Send>>,
) -> ApiResult<serde_json::Value> {
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法导入目录树快照",
        ));
    }
    let sqlite_path =
        validate_drive_text(&req.sqlite_path, MAX_IMPORT_PATH_CHARS, true, "SQLite 路径")?
            .to_string();
    if sqlite_path.is_empty() {
        return Err(bad_request_err("请提供 SQLite 快照路径"));
    }
    let account_id =
        validate_optional_identifier(&req.account_id, MAX_DRIVE_IDENTIFIER_CHARS, "账号 ID")?
            .to_string();
    if account_id.is_empty() {
        return Err(bad_request_err("请提供归属账号 ID"));
    }
    let outcome = import_existing_sqlite_tree_service(
        &st.coord,
        ImportSqliteTreeInput {
            sqlite_path,
            account_id,
            import_root: st.import_root.clone(),
            blocking_fs_semaphore: Arc::clone(&st.blocking_fs_semaphore),
            fs_timeout,
        },
        #[cfg(test)]
        on_sqlite_scan,
    )
    .await
    .map_err(service_err)?;

    Ok(Json(json!({
        "drives_imported": outcome.drives_imported,
        "nodes_imported": outcome.nodes_imported
    })))
}
