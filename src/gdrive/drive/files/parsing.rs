use crate::models::CloudNode;
use chrono::DateTime;

pub(in crate::gdrive) fn parse_file_json(
    f: &serde_json::Value,
    drive_id: &str,
) -> Option<CloudNode> {
    let id = f.get("id")?.as_str()?.trim().to_string();
    if id.is_empty() {
        return None;
    }
    let name = f.get("name")?.as_str().unwrap_or_default().to_string();
    let raw_mime = f
        .get("mimeType")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let shortcut_target_id = f
        .pointer("/shortcutDetails/targetId")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let shortcut_target_mime = f
        .pointer("/shortcutDetails/targetMimeType")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    let effective_mime =
        if raw_mime == "application/vnd.google-apps.shortcut" && !shortcut_target_mime.is_empty() {
            shortcut_target_mime.as_str()
        } else {
            raw_mime
        };
    let is_dir = effective_mime == "application/vnd.google-apps.folder";

    let parent_id = f
        .get("parents")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .unwrap_or(if drive_id == "root" { "root" } else { "" })
        .to_string();

    let size = f
        .get("size")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<i64>().ok())
                .or_else(|| v.as_i64())
        })
        .unwrap_or(0)
        .max(0);
    let md5_checksum = f
        .get("md5Checksum")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let modified_time = f
        .get("modifiedTime")
        .and_then(|v| v.as_str())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.timestamp())
        .unwrap_or(0);

    Some(CloudNode {
        id,
        drive_id: drive_id.to_string(),
        parent_id,
        name,
        mime_type: effective_mime.to_string(),
        is_dir,
        size,
        md5_checksum,
        modified_time,
        shortcut_target_id,
        shortcut_target_mime,
        trashed: false,
    })
}

#[cfg(test)]
mod tests {
    use super::parse_file_json;
    use serde_json::json;

    #[test]
    fn test_parse_file_json_rejects_missing_or_empty_id_and_missing_name() {
        assert!(parse_file_json(&json!({}), "drv-1").is_none());
        assert!(parse_file_json(&json!({ "id": "   ", "name": "a.mkv" }), "drv-1").is_none());
        assert!(parse_file_json(&json!({ "id": "f1" }), "drv-1").is_none());
    }

    #[test]
    fn test_parse_file_json_regular_file_and_shortcuts() {
        let file = parse_file_json(
            &json!({
                "id": "f1",
                "name": "movie.mkv",
                "mimeType": "video/x-matroska",
                "parents": ["p1"],
                "size": "4096",
                "md5Checksum": "abc123",
                "modifiedTime": "2024-06-01T12:00:00Z"
            }),
            "drv-1",
        )
        .unwrap();
        assert_eq!(file.id, "f1");
        assert_eq!(file.parent_id, "p1");
        assert!(!file.is_dir);
        assert_eq!(file.size, 4096);
        assert_eq!(file.md5_checksum, "abc123");
        assert_eq!(file.modified_time, 1_717_243_200);

        let folder_shortcut = parse_file_json(
            &json!({
                "id": "sc1",
                "name": "Linked Dir",
                "mimeType": "application/vnd.google-apps.shortcut",
                "shortcutDetails": {
                    "targetId": "target-dir",
                    "targetMimeType": "application/vnd.google-apps.folder"
                },
                "size": -5
            }),
            "root",
        )
        .unwrap();
        assert!(folder_shortcut.is_dir);
        assert_eq!(folder_shortcut.parent_id, "root");
        assert_eq!(folder_shortcut.shortcut_target_id, "target-dir");
        assert_eq!(folder_shortcut.size, 0);
    }
}
