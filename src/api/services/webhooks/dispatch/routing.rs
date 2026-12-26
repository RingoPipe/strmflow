use super::super::validation::WebhookOutcome;
use super::library_deleted::dispatch_emby_library_deleted;
use super::library_new::dispatch_emby_library_new;
use crate::api::ApiState;
use crate::models::AppConfig;

struct EmbyWebhookEvent {
    event_name: String,
    item_name: String,
    item_path: String,
    item_id: String,
    source_dialect: &'static str,
}

fn non_empty_str(val: Option<&serde_json::Value>) -> Option<&str> {
    val.and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn map_jellyfin_notification_type(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "itemadded" => "library.new".to_string(),
        "itemdeleted" => "library.deleted".to_string(),
        _ => raw.trim().to_string(),
    }
}

fn extract_emby_webhook_event(payload: &serde_json::Value) -> EmbyWebhookEvent {
    let (event_name, source_dialect) = if let Some(ev) = non_empty_str(payload.get("Event")) {
        (ev.to_string(), "Emby")
    } else if let Some(nt) = non_empty_str(payload.get("NotificationType")) {
        (map_jellyfin_notification_type(nt), "Jellyfin")
    } else {
        (String::new(), "Emby")
    };

    let item_name = non_empty_str(payload.pointer("/Item/Name"))
        .or_else(|| non_empty_str(payload.get("Name")))
        .or_else(|| non_empty_str(payload.get("ItemName")))
        .unwrap_or("未知媒体")
        .to_string();
    let item_path = non_empty_str(payload.pointer("/Item/Path"))
        .or_else(|| non_empty_str(payload.get("Path")))
        .or_else(|| non_empty_str(payload.get("ItemPath")))
        .unwrap_or_default()
        .to_string();
    let item_id = non_empty_str(payload.pointer("/Item/Id"))
        .or_else(|| non_empty_str(payload.get("ItemId")))
        .unwrap_or_default()
        .to_string();

    EmbyWebhookEvent {
        event_name,
        item_name,
        item_path,
        item_id,
        source_dialect,
    }
}

fn normalize_jellyfin_payload(
    mut payload: serde_json::Value,
    event: &EmbyWebhookEvent,
) -> serde_json::Value {
    if event.source_dialect != "Jellyfin" {
        return payload;
    }
    let Some(obj) = payload.as_object_mut() else {
        return payload;
    };
    if !obj.contains_key("Event") && !event.event_name.is_empty() {
        obj.insert(
            "Event".to_string(),
            serde_json::Value::String(event.event_name.clone()),
        );
    }
    if !obj.contains_key("Item") {
        let mut item = serde_json::Map::new();
        if !event.item_name.is_empty() {
            item.insert(
                "Name".to_string(),
                serde_json::Value::String(event.item_name.clone()),
            );
        }
        if !event.item_path.is_empty() {
            item.insert(
                "Path".to_string(),
                serde_json::Value::String(event.item_path.clone()),
            );
        }
        if !event.item_id.is_empty() {
            item.insert(
                "Id".to_string(),
                serde_json::Value::String(event.item_id.clone()),
            );
        }
        for (src, dst) in [
            ("ItemType", "Type"),
            ("SeriesName", "SeriesName"),
            ("Overview", "Overview"),
            ("Year", "ProductionYear"),
            ("SeasonNumber", "ParentIndexNumber"),
            ("EpisodeNumber", "IndexNumber"),
        ] {
            if let Some(val) = obj.get(src).cloned() {
                item.insert(dst.to_string(), val);
            }
        }
        obj.insert("Item".to_string(), serde_json::Value::Object(item));
    }
    if !obj.contains_key("Server") {
        let mut server = serde_json::Map::new();
        if let Some(id) = obj.get("ServerId").cloned() {
            server.insert("Id".to_string(), id);
        }
        if let Some(name) = obj.get("ServerName").cloned() {
            server.insert("Name".to_string(), name);
        }
        if !server.is_empty() {
            obj.insert("Server".to_string(), serde_json::Value::Object(server));
        }
    }
    payload
}

pub(in crate::api) async fn handle_emby_inbound_webhook_service(
    st: &ApiState,
    cfg: &AppConfig,
    payload: serde_json::Value,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    server_id: &str,
) -> WebhookOutcome {
    let event = extract_emby_webhook_event(&payload);
    let payload = normalize_jellyfin_payload(payload, &event);

    st.coord.emit_log(
        "INFO",
        "EmbyWebhook",
        format!(
            "收到 {} 回调事件 '{}'：{} ({})",
            event.source_dialect, event.event_name, event.item_name, event.item_path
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
