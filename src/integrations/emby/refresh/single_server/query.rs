use anyhow::Result;

use crate::integrations::emby::client::{EmbyClient, EMBY_ITEMS_QUERY_TIMEOUT};
use crate::integrations::emby::library::is_valid_emby_item_id;
use crate::integrations::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, IntegrationOutcome,
    MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};

pub(super) async fn query_item_ids_by_path(
    client: &EmbyClient<'_>,
    emby_path: &str,
) -> Result<Vec<String>> {
    let (resp, mut pending) = client
        .get(
            "/emby/Items",
            &[
                ("Recursive", "true"),
                ("Path", emby_path),
                ("Fields", "Path"),
            ],
            Some(EMBY_ITEMS_QUERY_TIMEOUT),
        )
        .await?;

    if !resp.status().is_success() {
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        return Ok(Vec::new());
    }

    match read_bounded_json::<serde_json::Value>(resp, MAX_JSON_RESPONSE_BYTES).await {
        Ok(v) => {
            if let Some(m) = pending.take() {
                m.record(IntegrationOutcome::Success);
            }
            let item_ids = v
                .get("Items")
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|it| {
                    let raw = it.get("Id").and_then(|v| v.as_str())?;
                    let trimmed = raw.trim();
                    if is_valid_emby_item_id(trimmed) {
                        Some(trimmed.to_string())
                    } else {
                        tracing::debug!(
                            item_id = %raw,
                            "Skipping Emby item refresh for invalid item ID"
                        );
                        None
                    }
                })
                .collect();
            Ok(item_ids)
        }
        Err(err) => {
            if let Some(m) = pending.take() {
                m.record(outcome_for_body_error(&err));
            }
            Ok(Vec::new())
        }
    }
}
