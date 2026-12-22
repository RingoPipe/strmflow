use crate::models::CloudNode;
use chrono::DateTime;

pub(in crate::gdrive) fn parse_file_json(
    f: &serde_json::Value,
    drive_id: &str,
) -> Option<CloudNode> {
    let id = f.get("id")?.as_str()?.to_string();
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
        .unwrap_or(0);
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
