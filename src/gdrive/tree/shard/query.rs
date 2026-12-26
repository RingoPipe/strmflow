use super::types::TimeShard;
use crate::models::CloudNode;
use std::fmt::Write as _;

pub(super) fn build_shard_query_expr(shard: &TimeShard) -> String {
    let mut q_expr = String::with_capacity(96);
    q_expr.push_str("trashed = false");
    if let Some(ref s) = shard.start_iso {
        let _ = write!(&mut q_expr, " and modifiedTime >= '{}'", s);
    }
    if let Some(ref e) = shard.end_iso {
        let _ = write!(&mut q_expr, " and modifiedTime < '{}'", e);
    }
    q_expr
}

pub(super) fn build_shard_page_query(
    q_expr: &str,
    drive_id: &str,
    is_team_drive: bool,
    use_order_by_desc: bool,
    page_token: &str,
) -> Vec<(&'static str, String)> {
    let mut q = vec![
        ("pageSize", "1000".to_string()),
        ("q", q_expr.to_string()),
        ("supportsAllDrives", "true".to_string()),
        ("includeItemsFromAllDrives", "true".to_string()),
        (
            "fields",
            "incompleteSearch,nextPageToken,files(id,name,parents,mimeType,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType))"
                .to_string(),
        ),
    ];
    if use_order_by_desc {
        q.push(("orderBy", "modifiedTime desc".to_string()));
    }
    if is_team_drive && drive_id != "root" {
        q.push(("corpora", "drive".to_string()));
        q.push(("driveId", drive_id.to_string()));
    } else {
        q.push(("corpora", "user".to_string()));
    }
    if !page_token.is_empty() {
        q.push(("pageToken", page_token.to_string()));
    }
    q
}

pub(super) fn collect_shard_page_nodes(
    val: &serde_json::Value,
    drive_id: &str,
    out: &mut Vec<CloudNode>,
    is_monotonic_desc: &mut bool,
    prev_mtime: &mut Option<i64>,
    min_seen_ts: &mut Option<i64>,
) -> usize {
    let mut added = 0usize;
    if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
        for f in files {
            if let Some(node) = crate::gdrive::drive::parse_file_json(f, drive_id) {
                if node.modified_time > 0 {
                    if let Some(prev) = *prev_mtime {
                        if node.modified_time > prev.saturating_add(1) {
                            *is_monotonic_desc = false;
                        }
                    }
                    *prev_mtime = Some(node.modified_time);
                    *min_seen_ts =
                        Some(min_seen_ts.map_or(node.modified_time, |m| m.min(node.modified_time)));
                }
                out.push(node);
                added += 1;
            }
        }
    }
    added
}
