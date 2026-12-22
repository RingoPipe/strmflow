use crate::models::{DownstreamChangeEvent, EmbyServerConfig};
use crate::path_utils::parent_slash_path;
use serde_json::json;
use std::collections::HashSet;

use super::super::super::events::optimize_deep_refresh_paths;
use super::super::super::mapping::apply_prefix_rules;
use super::super::subtitles::is_external_subtitle_path;

pub(super) struct ServerChangeJob {
    pub(super) srv: EmbyServerConfig,
    pub(super) updates: Vec<serde_json::Value>,
    pub(super) optimized_deep: Vec<String>,
    pub(super) subtitle_events: Vec<(String, bool)>,
}

pub(super) fn has_subtitle_sync_targets(
    servers: &[EmbyServerConfig],
    raw_events: &[DownstreamChangeEvent],
) -> bool {
    servers.iter().any(|s| {
        s.enabled
            && s.sync_subtitles_via_strm_assistant
            && !s.host.trim().is_empty()
            && !s.api_key.trim().is_empty()
    }) && raw_events
        .iter()
        .any(|e| is_external_subtitle_path(&e.local_path))
}

pub(super) fn build_server_change_job(
    srv: &EmbyServerConfig,
    optimized: &[DownstreamChangeEvent],
    raw_events: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Option<ServerChangeJob> {
    let mut updates = Vec::new();
    let mut deep_refresh_paths = HashSet::new();
    let mapped_protected: Vec<String> = protected_roots
        .iter()
        .map(|r| apply_prefix_rules(r, &srv.path_mappings))
        .collect();

    for ev in optimized {
        let allow = match ev.media_kind.as_str() {
            "strm" | "folder" => {
                if ev.action == "wash_upgrade" {
                    srv.refresh_on_wash
                } else {
                    srv.refresh_on_strm
                }
            }
            "metadata" => srv.refresh_on_metadata,
            _ => true,
        };
        if !allow {
            continue;
        }
        let mapped_path = apply_prefix_rules(&ev.local_path, &srv.path_mappings);
        let update_type = match ev.action.as_str() {
            "delete" => "Deleted",
            "create" => "Created",
            _ => "Modified",
        };
        updates.push(json!({ "Path": mapped_path, "UpdateType": update_type }));

        if ev.action == "update_meta" || ev.action == "wash_upgrade" {
            let target = if ev.media_kind == "metadata" {
                parent_slash_path(&mapped_path)
            } else {
                mapped_path
            };
            deep_refresh_paths.insert(target);
        }
    }

    let mut subtitle_events = Vec::new();
    if srv.sync_subtitles_via_strm_assistant {
        let mut seen = HashSet::new();
        for ev in raw_events {
            if is_external_subtitle_path(&ev.local_path) {
                let is_delete = ev.action == "delete";
                if seen.insert((ev.local_path.clone(), is_delete)) {
                    subtitle_events.push((ev.local_path.clone(), is_delete));
                }
            }
        }
    }

    let optimized_deep = optimize_deep_refresh_paths(&deep_refresh_paths, &mapped_protected);
    if updates.is_empty() && optimized_deep.is_empty() && subtitle_events.is_empty() {
        return None;
    }
    Some(ServerChangeJob {
        srv: srv.clone(),
        updates,
        optimized_deep,
        subtitle_events,
    })
}
