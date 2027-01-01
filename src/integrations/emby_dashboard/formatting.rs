use anyhow::{bail, Result};

use super::super::emby::EmbyLibraryBrief;
use super::super::http::normalize_base_url;

pub(in crate::integrations) fn is_valid_poster_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 128
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub(in crate::integrations) fn parse_virtual_folders(
    arr: Vec<serde_json::Value>,
) -> (Vec<EmbyLibraryBrief>, Vec<(String, String, String)>) {
    let mut libraries = Vec::with_capacity(arr.len());
    let mut lib_loc_pairs = Vec::new();
    for item in arr {
        let name = item
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let item_id = item
            .get("ItemId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let locations: Vec<String> = item
            .get("Locations")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        for loc in &locations {
            lib_loc_pairs.push((
                normalize_base_url(loc).to_string(),
                item_id.clone(),
                name.clone(),
            ));
        }
        libraries.push(EmbyLibraryBrief {
            name,
            item_id,
            locations,
        });
    }
    (libraries, lib_loc_pairs)
}

pub(in crate::integrations) fn validate_poster_content_type(
    raw: Option<&str>,
) -> Result<&'static str> {
    let Some(value) = raw else {
        bail!("Emby 海报缺少 Content-Type 响应头");
    };
    let media_type = value
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match media_type.as_str() {
        "image/jpeg" => Ok("image/jpeg"),
        "image/png" => Ok("image/png"),
        "image/webp" => Ok("image/webp"),
        "image/gif" => Ok("image/gif"),
        "image/avif" => Ok("image/avif"),
        _ => {
            let cleaned: String = value
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            bail!(
                "不支持的 Emby 海报 Content-Type: {}",
                crate::outbound::truncate_body_for_log(&cleaned, 64)
            )
        }
    }
}

pub(in crate::integrations) fn normalize_media_title_key(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.ends_with(')') && s.len() >= 7 {
        if let Some(pos) = s.rfind('(') {
            if pos > 0 {
                let inside = &s[pos + 1..s.len() - 1];
                if inside.len() == 4 && inside.chars().all(|c| c.is_ascii_digit()) {
                    s = s[..pos].trim().to_string();
                }
            }
        }
    }
    s.chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '.' | '_'
                        | '-'
                        | '!'
                        | '！'
                        | '【'
                        | '】'
                        | '「'
                        | '」'
                        | '『'
                        | '』'
                        | ':'
                        | '：'
                        | '～'
                        | '~'
                        | '·'
                )
        })
        .flat_map(|c| c.to_lowercase())
        .collect()
}
