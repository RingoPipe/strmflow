use axum::body::Bytes;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, Default)]
pub(super) struct ManualWorkflowRunReq {
    #[serde(default)]
    pub entry_node_ids: Vec<String>,
    #[serde(default)]
    pub payload: serde_json::Value,
    #[serde(default)]
    pub r#async: bool,
}

#[derive(Deserialize, Default)]
pub(super) struct WorkflowWebhookQuery {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub r#async: bool,
}

pub(super) fn parse_webhook_payload(raw_body: &Bytes) -> serde_json::Value {
    if raw_body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(raw_body)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(raw_body) }))
    }
}
