use crate::api::drives::{clamp_log_field, WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS};
use crate::api::ApiState;
use crate::models::constant_time_eq;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::api) enum WebhookOutcome {
    Ok,
    NoContent,
    Forbidden,
    ServiceUnavailable,
    InternalError,
}

pub(in crate::api) struct GdWebhookInput<'a> {
    pub resource_state: &'a str,
    pub channel_id: String,
    pub channel_token: &'a str,
}

pub(super) fn validate_gd_webhook_token(
    st: &ApiState,
    expected_secret: &str,
    input: &GdWebhookInput<'_>,
) -> bool {
    let token_valid = !expected_secret.is_empty()
        && !input.channel_token.trim().is_empty()
        && (constant_time_eq(input.channel_token.as_bytes(), expected_secret.as_bytes())
            || st
                .webhook_grace
                .lock()
                .matches_grace_secret(input.channel_token));
    if token_valid {
        return true;
    }

    let suppressed_opt = st.webhook_grace.lock().should_log_auth_reject();
    if let Some(suppressed) = suppressed_opt {
        let clamped_channel_id =
            clamp_log_field(&input.channel_id, WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS);
        let clamped_resource_state =
            clamp_log_field(input.resource_state, WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS);
        tracing::warn!(
            channel_id = %clamped_channel_id,
            resource_state = %clamped_resource_state,
            token_present = !input.channel_token.trim().is_empty(),
            suppressed = suppressed,
            "Rejected Google Drive webhook request due to invalid X-Goog-Channel-Token"
        );
        let channel_label = if clamped_channel_id.is_empty() {
            "unknown"
        } else {
            &clamped_channel_id
        };
        let msg = if suppressed > 0 {
            format!(
                "拒绝了无效的 Google Push 回调请求（X-Goog-Channel-Token 校验失败，channel={}，期间已折叠 {} 次同类告警）",
                channel_label, suppressed
            )
        } else {
            format!(
                "拒绝了无效的 Google Push 回调请求（X-Goog-Channel-Token 校验失败，channel={}）",
                channel_label
            )
        };
        st.coord.emit_log("WARN", "GDWebhook", msg);
    }
    false
}

pub(in crate::api) fn verify_emby_webhook_secret(
    configured_secret: &str,
    provided_token: &str,
) -> bool {
    let expected = configured_secret.trim();
    if expected.is_empty() || provided_token.is_empty() {
        return false;
    }
    constant_time_eq(provided_token.as_bytes(), expected.as_bytes())
}

pub(in crate::api) fn is_emby_delete_excluded_with_case(
    local_p: &str,
    exclude_dirs: &str,
    case_insensitive: bool,
) -> bool {
    let clean_local = crate::path_utils::strip_windows_verbatim_prefix_str(local_p.trim());
    let norm_local = crate::path_utils::norm_slash_path_cow(&clean_local);
    if norm_local.is_empty() {
        return false;
    }
    let local_cmp = if case_insensitive {
        std::borrow::Cow::Owned(norm_local.to_lowercase())
    } else {
        norm_local
    };
    exclude_dirs
        .replace('；', ";")
        .split(';')
        .filter_map(|raw| {
            let clean_kw = crate::path_utils::strip_windows_verbatim_prefix_str(raw.trim());
            let norm_kw = crate::path_utils::norm_slash_path(&clean_kw);
            if norm_kw.is_empty() {
                None
            } else if case_insensitive {
                Some(norm_kw.to_lowercase())
            } else {
                Some(norm_kw)
            }
        })
        .any(|kw| local_cmp.contains(&kw))
}

pub(in crate::api) fn is_emby_delete_excluded(local_p: &str, exclude_dirs: &str) -> bool {
    is_emby_delete_excluded_with_case(local_p, exclude_dirs, cfg!(windows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{
        LoginRateLimiter, MetricsRuntimeOverrides, WebhookGraceState, ARCHIVE_DOWNLOAD_CONCURRENCY,
        BLOCKING_FS_CONCURRENCY, LOGIN_VERIFY_CONCURRENCY, SYNC_ALL_INCREMENTAL_CONCURRENCY,
        WEBHOOK_CONFIG_GRACE_WINDOW, WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
    };
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use parking_lot::Mutex;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn test_api_state(tmp: &tempfile::TempDir) -> ApiState {
        let db = Database::open(&tmp.path().join("wh_val.db")).unwrap();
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

    #[test]
    fn verify_emby_webhook_secret_checks_empty_and_constant_time_equality() {
        assert!(!verify_emby_webhook_secret("", "abc"));
        assert!(!verify_emby_webhook_secret("   ", "abc"));
        assert!(!verify_emby_webhook_secret("abc", ""));
        assert!(!verify_emby_webhook_secret("abc", "abd"));
        assert!(verify_emby_webhook_secret("  secret-123  ", "secret-123"));
    }

    #[test]
    fn is_emby_delete_excluded_with_case_normalizes_separators_fullwidth_and_case() {
        assert!(!is_emby_delete_excluded_with_case("", "/media/keep", false));
        assert!(!is_emby_delete_excluded_with_case(
            "/media/a.strm",
            " ; ； ",
            false
        ));
        assert!(is_emby_delete_excluded_with_case(
            r"\\?\C:\Media\Keep\Movie.strm",
            r"D:\Other；C:/media/keep",
            true
        ));
        assert!(!is_emby_delete_excluded_with_case(
            "/Media/Keep/Movie.strm",
            "/media/keep",
            false
        ));
        assert!(is_emby_delete_excluded_with_case(
            "/media/keep/Movie.strm",
            "/media/keep",
            false
        ));
    }

    #[tokio::test]
    async fn validate_gd_webhook_token_accepts_current_and_grace_secrets_and_rejects_invalid() {
        let tmp = tempfile::TempDir::new().unwrap();
        let st = test_api_state(&tmp);

        let good_input = GdWebhookInput {
            resource_state: "change",
            channel_id: "ch-1".into(),
            channel_token: "cur-secret",
        };
        assert!(validate_gd_webhook_token(&st, "cur-secret", &good_input));
        assert!(!validate_gd_webhook_token(&st, "", &good_input));

        let empty_tok = GdWebhookInput {
            resource_state: "change",
            channel_id: "ch-1".into(),
            channel_token: "   ",
        };
        assert!(!validate_gd_webhook_token(&st, "cur-secret", &empty_tok));

        // Record a previous secret in grace window and verify it is accepted during rotation.
        st.webhook_grace.lock().record_config_change(
            None,
            Some("prev-secret".to_string()),
            WEBHOOK_CONFIG_GRACE_WINDOW,
        );
        let grace_input = GdWebhookInput {
            resource_state: "change",
            channel_id: "ch-1".into(),
            channel_token: "prev-secret",
        };
        assert!(validate_gd_webhook_token(&st, "cur-secret", &grace_input));

        let wrong_input = GdWebhookInput {
            resource_state: "change",
            channel_id: String::new(),
            channel_token: "wrong-secret",
        };
        assert!(!validate_gd_webhook_token(&st, "cur-secret", &wrong_input));

        st.coord.shutdown_log_writer().await;
    }
}
