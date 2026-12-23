use super::super::validation::WebhookOutcome;
use super::library_deleted::dispatch_emby_library_deleted;
use super::library_new::dispatch_emby_library_new;
use crate::api::ApiState;
use crate::models::AppConfig;

struct EmbyWebhookEvent {
    event_name: String,
    item_name: String,
    item_path: String,
}

fn extract_emby_webhook_event(payload: &serde_json::Value) -> EmbyWebhookEvent {
    let event_name = payload
        .get("Event")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let item_name = payload
        .pointer("/Item/Name")
        .and_then(|v| v.as_str())
        .unwrap_or("未知媒体")
        .to_string();
    let item_path = payload
        .pointer("/Item/Path")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    EmbyWebhookEvent {
        event_name,
        item_name,
        item_path,
    }
}

pub(in crate::api) async fn handle_emby_inbound_webhook_service(
    st: &ApiState,
    cfg: &AppConfig,
    payload: serde_json::Value,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    server_id: &str,
) -> WebhookOutcome {
    let event = extract_emby_webhook_event(&payload);

    st.coord.emit_log(
        "INFO",
        "EmbyWebhook",
        format!(
            "收到 Emby 回调事件 '{}'：{} ({})",
            event.event_name, event.item_name, event.item_path
        ),
    );

    let server_id_hint = Some(server_id.trim()).filter(|s| !s.is_empty());

    if event.event_name == "library.new" && cfg.emby_webhook.push_library_new_to_notify {
        dispatch_emby_library_new(st, cfg, payload, uploaded_image, server_id_hint).await;
        return WebhookOutcome::Ok;
    }

    if event.event_name.contains("deleted")
        && cfg.emby_webhook.sync_delete_enabled
        && !event.item_path.is_empty()
    {
        return dispatch_emby_library_deleted(st, cfg, &payload, &event.item_path, server_id_hint)
            .await;
    }

    WebhookOutcome::Ok
}
