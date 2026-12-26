use crate::models::{EmbyServerConfig, MediaServerType};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use super::super::super::mapping::apply_prefix_rules;
use super::super::super::IntegrationDispatcher;
use super::super::client::EmbyClient;
use super::matching::find_paired_strm_paths_for_subtitle;
use super::sync::{
    run_strm_assistant_subtitle_batch, sync_single_item_via_strm_assistant, SubtitleBatchSummary,
};
use super::targets::{parse_emby_video_target, query_emby_items_by_path};

const MAX_DEFERRED_SUBTITLE_RECHECK_ITEMS: usize = 64;
const DEFERRED_SUBTITLE_RECHECK_DELAY: Duration = Duration::from_secs(30);

pub(in crate::integrations::emby) async fn sync_external_subtitles_for_events(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    subtitle_events: &[(String, bool)],
) -> Option<String> {
    if srv.server_type == MediaServerType::Jellyfin {
        tracing::info!(
            server_id = %srv.id,
            server_name = %srv.name,
            "Skipping StrmAssistant external subtitle sync on Jellyfin server"
        );
        return Some(format!(
            "Jellyfin [{}] 不支持 Emby 神医 SyncMediaInfo 外挂字幕接口，已跳过单集字幕同步",
            srv.name
        ));
    }
    let raw_events = subtitle_events.to_vec();
    let mapped_pairs: Vec<(String, String, bool)> = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        for (sub_path, is_delete) in raw_events {
            for strm_path in find_paired_strm_paths_for_subtitle(&sub_path) {
                out.push((strm_path, sub_path.clone(), is_delete));
            }
        }
        out
    })
    .await
    .unwrap_or_default();

    if mapped_pairs.is_empty() {
        return None;
    }

    let mut strm_to_subs: HashMap<String, Vec<(String, bool)>> = HashMap::new();
    for (local_strm, local_sub, is_delete) in mapped_pairs {
        let emby_strm = apply_prefix_rules(&local_strm, &srv.path_mappings);
        let emby_sub = apply_prefix_rules(&local_sub, &srv.path_mappings).replace('\\', "/");
        strm_to_subs
            .entry(emby_strm)
            .or_default()
            .push((emby_sub, is_delete));
    }

    let client = EmbyClient::from_server(dispatcher, srv);
    let mut ready_targets = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut deferred_recheck: Vec<(String, Vec<(String, bool)>)> = Vec::new();

    for (emby_strm, sub_expectations) in strm_to_subs {
        let items = query_emby_items_by_path(&client, &emby_strm).await;
        let mut matched_any = false;
        for it in items {
            if let Some(target) = parse_emby_video_target(&it) {
                matched_any = true;
                if target.has_media_streams {
                    if seen_ids.insert(target.id.clone()) {
                        ready_targets.push(target);
                    }
                } else if deferred_recheck.len() < MAX_DEFERRED_SUBTITLE_RECHECK_ITEMS {
                    deferred_recheck.push((emby_strm.clone(), sub_expectations.clone()));
                }
            }
        }
        if !matched_any && deferred_recheck.len() < MAX_DEFERRED_SUBTITLE_RECHECK_ITEMS {
            deferred_recheck.push((emby_strm, sub_expectations));
        }
    }

    let summary = if ready_targets.is_empty() {
        SubtitleBatchSummary::default()
    } else {
        run_strm_assistant_subtitle_batch(&client, ready_targets, false).await
    };

    if !deferred_recheck.is_empty() && !summary.unsupported_404 {
        spawn_deferred_subtitle_recheck(
            dispatcher,
            srv.clone(),
            deferred_recheck,
            DEFERRED_SUBTITLE_RECHECK_DELAY,
        );
    }

    if summary.unsupported_404 {
        return Some(format!(
            "Emby [{}] 未检测到神医 SyncMediaInfo 接口 (404)，已跳过外挂字幕单集同步",
            srv.name
        ));
    }
    if summary.updated == 0 && summary.skipped_no_media == 0 && summary.errors == 0 {
        return None;
    }
    Some(format!(
        "Emby [{}] 神医外挂字幕单集同步：更新 {} 条{}",
        srv.name,
        summary.updated,
        if summary.errors > 0 {
            format!("，失败 {} 条", summary.errors)
        } else {
            String::new()
        }
    ))
}

pub(in crate::integrations) fn spawn_deferred_subtitle_recheck(
    dispatcher: &IntegrationDispatcher,
    srv: EmbyServerConfig,
    deferred_recheck: Vec<(String, Vec<(String, bool)>)>,
    delay: Duration,
) -> bool {
    let mut shutdown_rx = dispatcher.shutdown_rx();
    if *shutdown_rx.borrow() || dispatcher.is_notify_closed() {
        return false;
    }
    let dispatcher_bg = dispatcher.detached_for_delivery();
    dispatcher.spawn_deferred_subtitle_task(async move {
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = crate::job_control::wait_for_shutdown(&mut shutdown_rx) => {
                return;
            }
        }
        if *shutdown_rx.borrow() {
            return;
        }
        let bg_client = EmbyClient::from_server(&dispatcher_bg, &srv);
        for (emby_strm, sub_expectations) in deferred_recheck {
            if *shutdown_rx.borrow() {
                return;
            }
            let items = query_emby_items_by_path(&bg_client, &emby_strm).await;
            for it in items {
                if *shutdown_rx.borrow() {
                    return;
                }
                let Some(target) = parse_emby_video_target(&it) else {
                    continue;
                };
                if !target.has_media_streams {
                    continue;
                }
                let needs_sync = sub_expectations.iter().any(|(sub_p, is_del)| {
                    if *is_del {
                        target.ext_sub_paths.contains(sub_p)
                    } else {
                        !target.ext_sub_paths.contains(sub_p)
                    }
                });
                if needs_sync {
                    let _ =
                        sync_single_item_via_strm_assistant(&bg_client, &target.id, true, false)
                            .await;
                }
            }
        }
    })
}
