use crate::api::services::drives::{import_existing_sqlite_tree_service, ImportSqliteTreeInput};
use crate::api::{service_err, ApiResult, ApiState};
use axum::{extract::State, Json};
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
    let outcome = import_existing_sqlite_tree_service(
        &st.coord,
        ImportSqliteTreeInput {
            sqlite_path: req.sqlite_path,
            account_id: req.account_id,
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
