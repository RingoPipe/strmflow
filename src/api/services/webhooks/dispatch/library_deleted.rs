use super::super::is_emby_delete_excluded;
use super::super::validation::WebhookOutcome;
use crate::api::ApiState;
use crate::engine::EmbyDeleteOutcome;
use crate::integrations::reverse_map_emby_path;
use crate::models::AppConfig;
use std::fmt::Display;
use std::path::PathBuf;

fn map_emby_delete_result<E: Display>(
    st: &ApiState,
    local_p: &str,
    result: Result<EmbyDeleteOutcome, E>,
) -> WebhookOutcome {
    match result {
        Ok(EmbyDeleteOutcome::Deleted(canonical_strm)) => {
            st.coord.emit_log(
                "INFO",
                "EmbyDeleteSync",
                format!(
                    "已响应 Emby 删除事件清理本地 STRM：{}",
                    canonical_strm.display()
                ),
            );
            WebhookOutcome::Ok
        }
        Ok(EmbyDeleteOutcome::Rejected) => {
            st.coord.emit_log(
                "WARN",
                "EmbyDeleteSync",
                format!("已拒绝删除未落在配置 STRM 根目录内的路径：{}", local_p),
            );
            WebhookOutcome::Ok
        }
        Ok(EmbyDeleteOutcome::SemaphoreClosed) => {
            st.coord.emit_log(
                "WARN",
                "EmbyDeleteSync",
                format!(
                    "文件系统并发队列已关闭，无法处理 Emby 删除事件：{}",
                    local_p
                ),
            );
            WebhookOutcome::ServiceUnavailable
        }
        Ok(EmbyDeleteOutcome::TimedOut { stage }) => {
            st.coord.emit_log(
                "WARN",
                "EmbyDeleteSync",
                format!("处理 Emby 删除事件超时（阶段 {}）：{}", stage, local_p),
            );
            WebhookOutcome::ServiceUnavailable
        }
        Ok(EmbyDeleteOutcome::ShuttingDown) => {
            st.coord.emit_log(
                "WARN",
                "EmbyDeleteSync",
                format!("服务正在关闭，已中止 Emby 删除事件：{}", local_p),
            );
            WebhookOutcome::ServiceUnavailable
        }
        Ok(EmbyDeleteOutcome::IoError { operation, message }) => {
            st.coord.emit_log(
                "ERROR",
                "EmbyDeleteSync",
                format!(
                    "处理 Emby 删除事件时发生文件系统 I/O 错误（{}，{}）：{}",
                    operation, local_p, message
                ),
            );
            WebhookOutcome::InternalError
        }
        Ok(EmbyDeleteOutcome::CircuitBreakerTriggered { .. } | EmbyDeleteOutcome::NotFound) => {
            WebhookOutcome::Ok
        }
        Err(err) => {
            st.coord.emit_log(
                "ERROR",
                "EmbyDeleteSync",
                format!("处理 Emby 删除事件失败（{}）：{}", local_p, err),
            );
            WebhookOutcome::ServiceUnavailable
        }
    }
}

pub(super) async fn dispatch_emby_library_deleted(
    st: &ApiState,
    cfg: &AppConfig,
    payload: &serde_json::Value,
    item_path: &str,
    server_id_hint: Option<&str>,
) -> WebhookOutcome {
    let hints = crate::integrations::extract_emby_webhook_server_hints(payload, server_id_hint);
    if matches!(
        crate::integrations::resolve_emby_webhook_server(&cfg.emby_servers, hints),
        crate::integrations::EmbyServerResolution::ExplicitServerUnknown
    ) {
        st.coord.emit_log(
            "WARN",
            "EmbyDeleteSync",
            format!(
                "已忽略未知或已停用服务器 '{}' 的 Emby 删除事件：{}",
                server_id_hint.unwrap_or_default(),
                item_path
            ),
        );
        return WebhookOutcome::Ok;
    }

    let local_p = reverse_map_emby_path(
        item_path,
        &cfg.emby_servers,
        hints.server_id_hint,
        hints.payload_server_id,
        hints.payload_server_name,
    );
    if is_emby_delete_excluded(&local_p, &cfg.emby_webhook.sync_delete_exclude_dirs) {
        return WebhookOutcome::Ok;
    }

    let pb = PathBuf::from(&local_p);
    let is_strm_candidate = pb
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("strm"))
        .unwrap_or(false);
    if !is_strm_candidate {
        return WebhookOutcome::Ok;
    }

    let result = st
        .coord
        .handle_emby_strm_delete(cfg, &pb, &st.blocking_fs_semaphore)
        .await;
    map_emby_delete_result(st, &local_p, result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{
        LoginRateLimiter, MetricsRuntimeOverrides, WebhookGraceState, ARCHIVE_DOWNLOAD_CONCURRENCY,
        BLOCKING_FS_CONCURRENCY, LOGIN_VERIFY_CONCURRENCY, SYNC_ALL_INCREMENTAL_CONCURRENCY,
        WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
    };
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use parking_lot::Mutex;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn make_state(tmp: &tempfile::TempDir) -> ApiState {
        let db = Database::open(&tmp.path().join("wh_del.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled();
        let (_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        ApiState {
            coord,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install test prometheus recorder"),
            metrics_overrides: MetricsRuntimeOverrides::default(),
            import_root: tmp.path().to_path_buf(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
                ARCHIVE_DOWNLOAD_CONCURRENCY,
            )),
            shutdown_rx,
        }
    }

    #[tokio::test]
    async fn map_emby_delete_result_maps_every_outcome_variant_correctly() {
        let tmp = tempfile::TempDir::new().unwrap();
        let st = make_state(&tmp);

        assert_eq!(
            map_emby_delete_result::<&str>(
                &st,
                "/m/a.strm",
                Ok(EmbyDeleteOutcome::Deleted(PathBuf::from("/m/a.strm")))
            ),
            WebhookOutcome::Ok
        );
        assert_eq!(
            map_emby_delete_result::<&str>(&st, "/m/a.strm", Ok(EmbyDeleteOutcome::Rejected)),
            WebhookOutcome::Ok
        );
        assert_eq!(
            map_emby_delete_result::<&str>(&st, "/m/a.strm", Ok(EmbyDeleteOutcome::NotFound)),
            WebhookOutcome::Ok
        );
        assert_eq!(
            map_emby_delete_result::<&str>(
                &st,
                "/m/a.strm",
                Ok(EmbyDeleteOutcome::CircuitBreakerTriggered {
                    path: PathBuf::from("/m/a.strm"),
                    batch_id: "batch-1".into(),
                })
            ),
            WebhookOutcome::Ok
        );
        assert_eq!(
            map_emby_delete_result::<&str>(
                &st,
                "/m/a.strm",
                Ok(EmbyDeleteOutcome::SemaphoreClosed)
            ),
            WebhookOutcome::ServiceUnavailable
        );
        assert_eq!(
            map_emby_delete_result::<&str>(
                &st,
                "/m/a.strm",
                Ok(EmbyDeleteOutcome::TimedOut {
                    stage: "canonicalize"
                })
            ),
            WebhookOutcome::ServiceUnavailable
        );
        assert_eq!(
            map_emby_delete_result::<&str>(&st, "/m/a.strm", Ok(EmbyDeleteOutcome::ShuttingDown)),
            WebhookOutcome::ServiceUnavailable
        );
        assert_eq!(
            map_emby_delete_result::<&str>(
                &st,
                "/m/a.strm",
                Ok(EmbyDeleteOutcome::IoError {
                    operation: "remove_file",
                    message: "permission denied".into(),
                })
            ),
            WebhookOutcome::InternalError
        );
        assert_eq!(
            map_emby_delete_result(&st, "/m/a.strm", Err("db busy")),
            WebhookOutcome::ServiceUnavailable
        );

        st.coord.shutdown_log_writer().await;
    }
}
