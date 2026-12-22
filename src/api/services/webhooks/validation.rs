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
        tracing::warn!(
            channel_id = %clamped_channel_id,
            resource_state = %input.resource_state,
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
