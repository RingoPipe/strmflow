pub(super) fn match_library_name_for_path(item_path: &str, folders: &[(String, String)]) -> String {
    let norm_item = item_path.trim().replace('\\', "/");
    if norm_item.is_empty() {
        return String::new();
    }
    let mut best: Option<(usize, &str)> = None;
    for (folder_path, lib_name) in folders {
        let norm_folder = folder_path.trim().replace('\\', "/");
        let trimmed = norm_folder.trim_end_matches('/');
        if trimmed.is_empty() || lib_name.trim().is_empty() {
            continue;
        }
        let norm_item_low = norm_item.to_ascii_lowercase();
        let trimmed_low = trimmed.to_ascii_lowercase();
        let matches = norm_item_low == trimmed_low
            || norm_item_low
                .strip_prefix(&trimmed_low)
                .is_some_and(|rest| rest.starts_with('/'));
        if matches && best.is_none_or(|(len, _)| trimmed.len() > len) {
            best = Some((trimmed.len(), lib_name.trim()));
        }
    }
    best.map(|(_, name)| name.to_string()).unwrap_or_default()
}

pub(super) fn parse_selectable_media_folders(arr: &[serde_json::Value]) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for lib in arr {
        let name = lib.get("Name").and_then(|v| v.as_str()).unwrap_or_default();
        if let Some(subs) = lib.get("SubFolders").and_then(|v| v.as_array()) {
            for sub in subs {
                if let Some(p) = sub.get("Path").and_then(|v| v.as_str()) {
                    pairs.push((p.to_string(), name.to_string()));
                }
            }
        }
    }
    pairs
}

pub(super) fn extract_collection_folder_name(ancestors: &[serde_json::Value]) -> String {
    for anc in ancestors {
        let typ = anc.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
        if typ.eq_ignore_ascii_case("CollectionFolder") {
            if let Some(name) = anc
                .get("Name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return name.to_string();
            }
        }
    }
    String::new()
}

pub(in crate::integrations::emby) fn is_valid_emby_item_id(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn match_library_name_for_path_prefers_longest_prefix_and_normalizes_separators() {
        let folders = vec![
            ("/media".to_string(), "All Media".to_string()),
            ("/media/anime/".to_string(), "Anime".to_string()),
            (
                "/media/anime_movies".to_string(),
                "Anime Movies".to_string(),
            ),
        ];

        assert_eq!(
            match_library_name_for_path(r"\MEDIA\Anime\Show\S01E01.strm", &folders),
            "Anime"
        );
        assert_eq!(
            match_library_name_for_path("/media/anime_movies/Film.strm", &folders),
            "Anime Movies"
        );
        assert_eq!(match_library_name_for_path("   ", &folders), "");
    }

    #[test]
    fn parse_selectable_media_folders_flattens_subfolders() {
        let payload = vec![
            json!({
                "Name": "Movies",
                "SubFolders": [
                    { "Path": "/media/movies" },
                    { "Path": "/media/4k-movies" }
                ]
            }),
            json!({
                "Name": "Empty",
                "SubFolders": []
            }),
        ];

        assert_eq!(
            parse_selectable_media_folders(&payload),
            vec![
                ("/media/movies".to_string(), "Movies".to_string()),
                ("/media/4k-movies".to_string(), "Movies".to_string()),
            ]
        );
    }

    #[test]
    fn extract_collection_folder_name_finds_first_non_empty_collection_folder() {
        let ancestors = vec![
            json!({ "Type": "Series", "Name": "Show" }),
            json!({ "Type": "collectionfolder", "Name": "  " }),
            json!({ "Type": "CollectionFolder", "Name": " TV Shows " }),
        ];

        assert_eq!(extract_collection_folder_name(&ancestors), "TV Shows");
        assert_eq!(extract_collection_folder_name(&[]), "");
    }
}
