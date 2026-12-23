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
