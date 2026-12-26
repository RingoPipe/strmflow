pub(in super::super::super) fn provider_id_ci(item: &serde_json::Value, wanted: &str) -> String {
    item.get("ProviderIds")
        .and_then(|v| v.as_object())
        .and_then(|map| {
            map.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(wanted))
                .and_then(|(_, v)| v.as_str())
        })
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

pub(super) fn trimmed_str<'a>(val: &'a serde_json::Value, key: &str) -> &'a str {
    val.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
}

pub(super) fn u32_field(val: &serde_json::Value, key: &str) -> Option<u32> {
    val.get(key)
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
}

pub(super) fn map_media_kind(item_type: &str) -> &'static str {
    match item_type {
        "Movie" => "movie",
        "Episode" => "episode",
        "Series" | "Season" => "series",
        _ => "other",
    }
}

pub(super) fn resolve_card_title(
    payload: &serde_json::Value,
    media_kind: &str,
    item_name: &str,
    series_name: &str,
) -> String {
    if (media_kind == "episode" || media_kind == "series") && !series_name.is_empty() {
        series_name.to_string()
    } else if !item_name.is_empty() {
        item_name.to_string()
    } else {
        payload
            .get("Title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("未知媒体")
            .to_string()
    }
}

pub(super) fn resolve_library_name(
    payload: &serde_json::Value,
    item: &serde_json::Value,
) -> String {
    payload
        .get("LibraryName")
        .or_else(|| item.get("LibraryName"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

pub(super) fn extract_poster(
    uploaded_image: Option<(Vec<u8>, &'static str)>,
) -> (Option<Vec<u8>>, Option<&'static str>) {
    match uploaded_image {
        Some((bytes, ctype)) if !bytes.is_empty() => (Some(bytes), Some(ctype)),
        _ => (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn provider_id_ci_matches_case_insensitively_and_trims() {
        let item = json!({
            "ProviderIds": {
                "tMdB": "  12345  ",
                "IMDb": "tt9999999"
            }
        });
        assert_eq!(provider_id_ci(&item, "Tmdb"), "12345");
        assert_eq!(provider_id_ci(&item, "imdb"), "tt9999999");
        assert_eq!(provider_id_ci(&item, "Tvdb"), "");
    }

    #[test]
    fn map_media_kind_maps_known_and_unknown_types() {
        assert_eq!(map_media_kind("Movie"), "movie");
        assert_eq!(map_media_kind("Episode"), "episode");
        assert_eq!(map_media_kind("Series"), "series");
        assert_eq!(map_media_kind("Season"), "series");
        assert_eq!(map_media_kind("Audio"), "other");
    }

    #[test]
    fn resolve_card_title_follows_priority_chain() {
        let payload = json!({ "Title": "  Webhook Title  " });
        assert_eq!(
            resolve_card_title(&payload, "episode", "Ep 1", "My Series"),
            "My Series"
        );
        assert_eq!(
            resolve_card_title(&payload, "movie", "Inception", "Ignored Series"),
            "Inception"
        );
        assert_eq!(
            resolve_card_title(&payload, "other", "", ""),
            "Webhook Title"
        );
        let empty = json!({ "Title": "   " });
        assert_eq!(resolve_card_title(&empty, "other", "", ""), "未知媒体");
    }

    #[test]
    fn extract_poster_ignores_empty_bytes() {
        assert_eq!(extract_poster(None), (None, None));
        assert_eq!(
            extract_poster(Some((Vec::new(), "image/jpeg"))),
            (None, None)
        );
        assert_eq!(
            extract_poster(Some((vec![1, 2, 3], "image/png"))),
            (Some(vec![1, 2, 3]), Some("image/png"))
        );
    }
}
