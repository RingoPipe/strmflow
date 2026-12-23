use super::super::http::{
    join_url, outcome_for_body_error, read_bounded_json, read_bounded_text, send_measured_deferred,
    validate_target_url, IntegrationOutcome, IntegrationTarget, MAX_CONTROL_RESPONSE_BYTES,
};
use super::super::IntegrationDispatcher;
use super::response::{check_alist_json_code, redact_alist_secret};
use crate::models::AlistTarget;
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use std::time::Duration;

pub(in super::super) async fn test_alist(
    dispatcher: &IntegrationDispatcher,
    target: &AlistTarget,
) -> Result<String> {
    let url = join_url(&target.host, "/api/public/settings");
    validate_target_url(dispatcher, IntegrationTarget::Alist, &url)?;
    let req = dispatcher
        .lan_client
        .get(&url)
        .timeout(Duration::from_secs(15));
    let (resp, mut pending_metric) = send_measured_deferred(IntegrationTarget::Alist, req)
        .await
        .map_err(|e| e.without_url())?;
    let status = resp.status();
    if !status.is_success() {
        let txt = read_bounded_text(resp, MAX_CONTROL_RESPONSE_BYTES)
            .await
            .unwrap_or_default();
        tracing::warn!(
            target_name = %target.name,
            status = status.as_u16(),
            body_snippet = %redact_alist_secret(&truncate_body_for_log(&txt, 256), &target.token),
            "Alist test returned non-success status"
        );
        bail!(
            "Alist [{}] 连接失败 (HTTP {})",
            target.name,
            status.as_u16()
        );
    }
    let val: serde_json::Value = match read_bounded_json(resp, MAX_CONTROL_RESPONSE_BYTES).await {
        Ok(v) => v,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(outcome_for_body_error(&e));
            }
            bail!("Alist [{}] 响应解析失败: {}", target.name, e);
        }
    };
    if let Err((code, safe_msg)) = check_alist_json_code(&val, &target.token) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        tracing::warn!(
            target_name = %target.name,
            code,
            message = %safe_msg,
            "Alist test returned non-200 application code"
        );
        bail!("Alist [{}] 返回错误 (code {})", target.name, code);
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    let ver = val
        .pointer("/data/version")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    Ok(format!("Alist [{}] 连接成功（版本: {}）", target.name, ver))
}
