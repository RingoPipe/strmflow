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

fn parse_u32_json_value(val: &serde_json::Value) -> Option<serde_json::Value> {
    if let Some(n) = val.as_u64().and_then(|n| u32::try_from(n).ok()) {
        return Some(serde_json::Value::Number(n.into()));
    }
    val.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u32>().ok())
        .map(|n| serde_json::Value::Number(n.into()))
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
            ("SeriesId", "SeriesId"),
            ("Overview", "Overview"),
        ] {
            if let Some(val) = non_empty_str(obj.get(src)) {
                item.insert(dst.to_string(), serde_json::Value::String(val.to_string()));
            }
        }
        for (src, dst) in [
            ("Year", "ProductionYear"),
            ("SeasonNumber", "ParentIndexNumber"),
            ("EpisodeNumber", "IndexNumber"),
        ] {
            if let Some(val) = obj.get(src).and_then(parse_u32_json_value) {
                item.insert(dst.to_string(), val);
            }
        }
        obj.insert("Item".to_string(), serde_json::Value::Object(item));
    }
    if !obj.contains_key("Server") {
        let mut server = serde_json::Map::new();
        if let Some(id) = non_empty_str(obj.get("ServerId")) {
            server.insert("Id".to_string(), serde_json::Value::String(id.to_string()));
        }
        if let Some(name) = non_empty_str(obj.get("ServerName")) {
            server.insert(
                "Name".to_string(),
                serde_json::Value::String(name.to_string()),
            );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::parse_emby_media_card_from_payload_with_mp;
    use serde_json::json;

    #[test]
    fn normalize_jellyfin_payload_coerces_numeric_strings_skips_empty_and_maps_series_id() {
        let raw = json!({
            "NotificationType": "ItemAdded",
            "Name": "Pilot",
            "ItemId": "ep-1",
            "ItemType": "Episode",
            "Path": "/media/Shows/Test/S02E05.strm",
            "ServerId": "jf-srv-1",
            "ServerName": "MainJF",
            "SeriesName": "Test Show",
            "SeriesId": "series-42",
            "SeasonNumber": "2",
            "EpisodeNumber": "5",
            "Year": "2024"
        });
        let event = extract_emby_webhook_event(&raw);
        let normalized = normalize_jellyfin_payload(raw, &event);

        assert_eq!(normalized["Event"], "library.new");
        assert_eq!(normalized["Item"]["Type"], "Episode");
        assert_eq!(normalized["Item"]["SeriesId"], "series-42");
        assert_eq!(normalized["Item"]["ProductionYear"], 2024);
        assert_eq!(normalized["Item"]["ParentIndexNumber"], 2);
        assert_eq!(normalized["Item"]["IndexNumber"], 5);

        let (card, _, _) = parse_emby_media_card_from_payload_with_mp(&normalized, "", None, None);
        assert_eq!(card.media_kind, "episode");
        assert_eq!(card.year, Some(2024));
        assert_eq!(card.series_id, "series-42");
        assert_eq!(card.season_number, Some(2));
        assert_eq!(card.episode_numbers, vec![5]);
    }

    #[test]
    fn normalize_jellyfin_payload_omits_empty_and_non_numeric_template_fields() {
        let raw = json!({
            "NotificationType": "ItemAdded",
            "Name": "Dune",
            "ItemId": "mov-1",
            "ItemType": "Movie",
            "Path": "/media/Movies/Dune.strm",
            "SeriesName": "",
            "SeriesId": "   ",
            "SeasonNumber": "",
            "EpisodeNumber": "{{EpisodeNumber}}",
            "Year": 2021
        });
        let event = extract_emby_webhook_event(&raw);
        let normalized = normalize_jellyfin_payload(raw, &event);

        let item = normalized["Item"].as_object().expect("Item object");
        assert_eq!(item.get("ProductionYear"), Some(&json!(2021)));
        assert!(!item.contains_key("SeriesName"));
        assert!(!item.contains_key("SeriesId"));
        assert!(!item.contains_key("ParentIndexNumber"));
        assert!(!item.contains_key("IndexNumber"));
    }

    #[test]
    fn extract_emby_webhook_event_handles_dialects_and_field_fallbacks() {
        let emby = extract_emby_webhook_event(&json!({
            "Event": "library.deleted",
            "Item": { "Name": "Interstellar", "Path": "/m/Interstellar.strm", "Id": "i-1" }
        }));
        assert_eq!(emby.source_dialect, "Emby");
        assert_eq!(emby.event_name, "library.deleted");
        assert_eq!(emby.item_name, "Interstellar");
        assert_eq!(emby.item_path, "/m/Interstellar.strm");
        assert_eq!(emby.item_id, "i-1");

        let jf_del = extract_emby_webhook_event(&json!({
            "NotificationType": "ItemDeleted",
            "ItemName": "OldMovie",
            "ItemPath": "/m/OldMovie.strm",
            "ItemId": "jf-9"
        }));
        assert_eq!(jf_del.source_dialect, "Jellyfin");
        assert_eq!(jf_del.event_name, "library.deleted");
        assert_eq!(jf_del.item_name, "OldMovie");
        assert_eq!(jf_del.item_path, "/m/OldMovie.strm");
        assert_eq!(jf_del.item_id, "jf-9");

        let jf_custom = extract_emby_webhook_event(&json!({
            "NotificationType": "PlaybackStart"
        }));
        assert_eq!(jf_custom.source_dialect, "Jellyfin");
        assert_eq!(jf_custom.event_name, "PlaybackStart");
        assert_eq!(jf_custom.item_name, "未知媒体");
        assert!(jf_custom.item_path.is_empty());

        let empty = extract_emby_webhook_event(&json!({}));
        assert_eq!(empty.source_dialect, "Emby");
        assert!(empty.event_name.is_empty());
        assert_eq!(empty.item_name, "未知媒体");
    }

    #[test]
    fn parse_u32_json_value_handles_numbers_strings_and_overflows() {
        assert_eq!(parse_u32_json_value(&json!(42)), Some(json!(42)));
        assert_eq!(parse_u32_json_value(&json!("  7 ")), Some(json!(7)));
        assert_eq!(parse_u32_json_value(&json!(-1)), None);
        assert_eq!(parse_u32_json_value(&json!(u64::from(u32::MAX) + 1)), None);
        assert_eq!(parse_u32_json_value(&json!("")), None);
        assert_eq!(parse_u32_json_value(&json!("abc")), None);
        assert_eq!(parse_u32_json_value(&json!(null)), None);
    }

    #[test]
    fn normalize_jellyfin_payload_passes_through_emby_and_skips_empty_server() {
        let emby_raw = json!({"Event": "library.new", "Name": "Movie"});
        let ev = extract_emby_webhook_event(&emby_raw);
        let out = normalize_jellyfin_payload(emby_raw.clone(), &ev);
        assert_eq!(out, emby_raw);

        let jf_no_server = json!({
            "NotificationType": "ItemAdded",
            "Name": "Movie",
            "ServerId": "  ",
            "ServerName": ""
        });
        let jf_ev = extract_emby_webhook_event(&jf_no_server);
        let normalized = normalize_jellyfin_payload(jf_no_server, &jf_ev);
        assert!(normalized.get("Server").is_none());
    }
}
