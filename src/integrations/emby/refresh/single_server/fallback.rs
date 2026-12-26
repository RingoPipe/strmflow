use anyhow::{bail, Result};
use serde_json::json;

use crate::integrations::emby::client::{EmbyClient, EMBY_POST_TIMEOUT};
use crate::integrations::http::{
    drain_and_discard, read_bounded_text, IntegrationOutcome, MAX_CONTROL_RESPONSE_BYTES,
    MAX_DRAIN_BYTES,
};
use crate::outbound::truncate_body_for_log;

pub(super) async fn trigger_media_updated_fallback(
    client: &EmbyClient<'_>,
    server_name: &str,
    emby_path: &str,
) -> Result<String> {
    let (r, update_pending) = client
        .post_json(
            "/emby/Library/Media/Updated",
            &json!({ "Updates": [{ "Path": emby_path, "UpdateType": "Modified" }] }),
            EMBY_POST_TIMEOUT,
        )
        .await?;
    let status = r.status();
    if !status.is_success() {
        let body = read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES)
            .await
            .unwrap_or_default();
        tracing::warn!(
            server_name = %server_name,
            status = status.as_u16(),
            body_snippet = %client.redact_secret(&truncate_body_for_log(&body, 256)),
            "Emby /Library/Media/Updated returned non-success status"
        );
        bail!("Emby [{}] 刷新失败 (HTTP {})", server_name, status.as_u16());
    }
    drain_and_discard(r, MAX_DRAIN_BYTES).await;
    if let Some(m) = update_pending {
        m.record(IntegrationOutcome::Success);
    }
    Ok(format!(
        "Emby [{}] 已通过 /Library/Media/Updated 触发局部扫描 '{}'",
        server_name, emby_path
    ))
}
