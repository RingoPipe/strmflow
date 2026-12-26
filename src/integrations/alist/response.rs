use super::super::http::{
    classify_reqwest_error, read_bounded_text, IntegrationOutcome, PendingMeasurement,
    MAX_CONTROL_RESPONSE_BYTES,
};
use crate::outbound::truncate_body_for_log;
use reqwest::Response;

pub(super) fn redact_alist_secret(raw: &str, token: &str) -> String {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        raw.to_string()
    } else {
        raw.replace(trimmed, "***")
    }
}

pub(super) fn check_alist_json_code(
    val: &serde_json::Value,
    token: &str,
) -> std::result::Result<(), (i64, String)> {
    if !val.is_object() {
        let raw = val.to_string();
        let safe_msg = redact_alist_secret(&truncate_body_for_log(&raw, 128), token);
        return Err((-1, format!("unexpected non-object JSON: {}", safe_msg)));
    }
    if let Some(code) = val.get("code").and_then(|v| v.as_i64()) {
        if code != 200 {
            let msg = val
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let safe_msg = redact_alist_secret(&truncate_body_for_log(msg, 128), token);
            return Err((code, safe_msg));
        }
    }
    Ok(())
}

pub(super) async fn evaluate_refresh_success_response(
    resp: Response,
    mut pending_metric: Option<PendingMeasurement>,
    target_name: &str,
    token: &str,
    dir: &str,
) -> (bool, String) {
    let status = resp.status();
    let body = match read_bounded_text(resp, MAX_CONTROL_RESPONSE_BYTES).await {
        Ok(text) => text,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(classify_reqwest_error(&e));
            }
            return (false, format!("Alist [{}] 异常: {}", target_name, e));
        }
    };
    if !body.trim().is_empty() {
        let val: serde_json::Value = match serde_json::from_str(&body) {
            Ok(v) => v,
            Err(_) => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                tracing::warn!(
                    target_name = %target_name,
                    status = status.as_u16(),
                    body_snippet = %redact_alist_secret(&truncate_body_for_log(&body, 256), token),
                    "Alist refresh returned non-JSON response"
                );
                return (
                    false,
                    format!("Alist [{}] 响应解析失败 on '{}'", target_name, dir),
                );
            }
        };
        if let Err((code, safe_msg)) = check_alist_json_code(&val, token) {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            tracing::warn!(
                target_name = %target_name,
                code,
                message = %safe_msg,
                "Alist refresh returned non-200 application code"
            );
            return (
                false,
                format!(
                    "Alist [{}] 刷新失败 (code={}) on '{}'",
                    target_name, code, dir
                ),
            );
        }
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    (
        true,
        format!("Alist [{}] 刷新目录缓存 '{}'", target_name, dir),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redact_alist_secret_replaces_trimmed_token() {
        assert_eq!(
            redact_alist_secret("err with secret-123 inside", " secret-123 "),
            "err with *** inside"
        );
        assert_eq!(redact_alist_secret("unchanged", "   "), "unchanged");
    }

    #[test]
    fn check_alist_json_code_accepts_200_and_redacts_errors() {
        assert!(check_alist_json_code(&json!({"code": 200, "message": "ok"}), "tok").is_ok());
        assert!(check_alist_json_code(&json!({"data": {}}), "tok").is_ok());

        let (code, msg) =
            check_alist_json_code(&json!({"code": 401, "message": "invalid tok value"}), "tok")
                .unwrap_err();
        assert_eq!(code, 401);
        assert_eq!(msg, "invalid *** value");
    }
}
