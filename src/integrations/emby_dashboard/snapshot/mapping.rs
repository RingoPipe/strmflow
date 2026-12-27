use super::super::formatting::{is_valid_poster_tag, normalize_media_title_key};
use super::types::TitlePosterEntry;
use crate::models::{EmbyPosterItem, EmbyServerConfig};
use std::collections::HashMap;
use std::path::Path;

pub(super) fn build_poster_item(
    srv: &EmbyServerConfig,
    web_base: &str,
    emby_uid: &str,
    lib_loc_pairs: &[(String, String, String)],
    it: &serde_json::Value,
) -> Option<(EmbyPosterItem, Vec<TitlePosterEntry>)> {
    let iid = it
        .get("Id")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let name = it.get("Name").and_then(|x| x.as_str()).unwrap_or_default();
    if !is_valid_poster_tag(iid) || name.is_empty() {
        return None;
    }
    let primary_tag = it
        .get("ImageTags")
        .and_then(|x| x.get("Primary"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let has_primary = primary_tag.is_some();
    let poster_url = primary_tag.map(|tag| {
        if is_valid_poster_tag(tag) {
            format!("/api/emby/poster/{}/{}?tag={}", srv.id, iid, tag)
        } else {
            format!("/api/emby/poster/{}/{}", srv.id, iid)
        }
    });
    let safe_web_base = web_base.trim();
    let valid_web_base = (safe_web_base.starts_with("https://")
        || safe_web_base.starts_with("http://"))
        && !safe_web_base.chars().any(|c| c.is_control());
    let emby_web_url = valid_web_base.then(|| {
        format!(
            "{}/web/index.html#!/item?id={}&serverId={}",
            safe_web_base, iid, emby_uid
        )
    });

    let path_str = it.get("Path").and_then(|x| x.as_str()).unwrap_or_default();
    let mut title_entries = Vec::new();
    if let Some(ref pu) = poster_url {
        let norm_k = normalize_media_title_key(name);
        if !norm_k.is_empty() {
            title_entries.push((norm_k, (pu.clone(), emby_web_url.clone())));
        }
        if let Some(folder_seg) = Path::new(path_str).file_name().and_then(|s| s.to_str()) {
            let folder_key = normalize_media_title_key(folder_seg);
            if !folder_key.is_empty() {
                title_entries.push((folder_key, (pu.clone(), emby_web_url.clone())));
            }
        }
    }

    let (library_id, library_name) = lib_loc_pairs
        .iter()
        .find(|(loc, _, _)| !loc.is_empty() && path_str.starts_with(loc))
        .map(|(_, lid, ln)| (lid.clone(), ln.clone()))
        .unwrap_or_default();

    let item = EmbyPosterItem {
        server_id: srv.id.clone(),
        server_name: srv.name.clone(),
        emby_server_uid: emby_uid.to_string(),
        item_id: iid.to_string(),
        name: name.to_string(),
        item_type: it
            .get("Type")
            .and_then(|x| x.as_str())
            .unwrap_or("Series")
            .to_string(),
        year: it.get("ProductionYear").and_then(|x| x.as_i64()),
        rating: it.get("CommunityRating").and_then(|x| x.as_f64()),
        child_count: it
            .get("RecursiveItemCount")
            .or_else(|| it.get("ChildCount"))
            .and_then(|x| x.as_i64()),
        library_id,
        library_name,
        date_created: it
            .get("DateCreated")
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_string(),
        has_primary_image: has_primary,
        poster_url,
        emby_web_url,
    };
    Some((item, title_entries))
}

pub(in super::super) fn dedup_poster_wall_items(items: Vec<EmbyPosterItem>) -> Vec<EmbyPosterItem> {
    let mut out: Vec<EmbyPosterItem> = Vec::with_capacity(items.len());
    let mut seen: HashMap<(String, String, String, String, Option<i64>), usize> =
        HashMap::with_capacity(items.len());
    for item in items {
        let title_key = normalize_media_title_key(&item.name);
        let dedup_key = (
            item.server_id.clone(),
            item.library_name.trim().to_ascii_lowercase(),
            if title_key.is_empty() {
                item.item_id.clone()
            } else {
                title_key
            },
            item.item_type.trim().to_ascii_lowercase(),
            item.year,
        );
        if let Some(&existing_idx) = seen.get(&dedup_key) {
            if !out[existing_idx].has_primary_image && item.has_primary_image {
                out[existing_idx].has_primary_image = true;
                out[existing_idx].poster_url = item.poster_url;
            }
            continue;
        }
        seen.insert(dedup_key, out.len());
        out.push(item);
    }
    out
}
