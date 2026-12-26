use crate::integrations::emby::client::{EmbyClient, EMBY_ITEMS_QUERY_TIMEOUT};
use crate::integrations::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, CancelSignal, IntegrationOutcome,
    MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use crate::integrations::mapping::reverse_apply_prefix_rules_with_score;
use crate::integrations::IntegrationDispatcher;
use crate::models::EmbyServerConfig;
use crate::path_utils::norm_slash_path;
use anyhow::{bail, Result};

const AUDIT_PAGE_SIZE: usize = 500;
const AUDIT_MAX_PAGES: usize = 200;

pub(super) struct IndexedServerStrmItem {
    pub(super) item_id: String,
    pub(super) name: String,
    pub(super) server_path: String,
    pub(super) mapped_local_path: String,
}

fn is_strm_path(path: &str) -> bool {
    path.trim().to_ascii_lowercase().ends_with(".strm")
}

fn map_server_path_to_local(server_path: &str, srv: &EmbyServerConfig) -> String {
    if let Some((_score, mapped)) =
        reverse_apply_prefix_rules_with_score(server_path, &srv.path_mappings)
    {
        return norm_slash_path(&mapped);
    }
    norm_slash_path(server_path)
}

pub(super) async fn fetch_server_strm_items(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    library_id: Option<&str>,
) -> Result<Vec<IndexedServerStrmItem>> {
    let client = EmbyClient::from_server(dispatcher, srv);
    if client.base().is_empty() || srv.api_key.trim().is_empty() {
        bail!("请先配置 {} 地址与 API Key", srv.server_type.display_name());
    }

    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    let parent_id = library_id.map(str::trim).filter(|s| !s.is_empty());
    let mut items = Vec::new();
    let mut start_index = 0usize;

    for _page in 0..AUDIT_MAX_PAGES {
        if cancel.is_cancelled() {
            bail!("{} 媒体库审计已取消", srv.server_type.display_name());
        }
        let start_str = start_index.to_string();
        let limit_str = AUDIT_PAGE_SIZE.to_string();
        let mut query: Vec<(&str, &str)> = vec![
            ("Recursive", "true"),
            ("Fields", "Path"),
            ("IncludeItemTypes", "Movie,Episode,Video"),
            ("StartIndex", start_str.as_str()),
            ("Limit", limit_str.as_str()),
        ];
        if let Some(pid) = parent_id {
            query.push(("ParentId", pid));
        }

        let (resp, mut pending) = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("{} 媒体库审计已取消", srv.server_type.display_name()),
            res = client.get("/emby/Items", &query, Some(EMBY_ITEMS_QUERY_TIMEOUT)) => res?,
        };
        let status = resp.status();
        if !status.is_success() {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => bail!("{} 媒体库审计已取消", srv.server_type.display_name()),
                _ = drain_and_discard(resp, MAX_DRAIN_BYTES) => {}
            }
            bail!(
                "查询 {} 媒体库条目失败 (HTTP {})",
                srv.server_type.display_name(),
                status.as_u16()
            );
        }
        let read_res = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("{} 媒体库审计已取消", srv.server_type.display_name()),
            res = read_bounded_json(resp, MAX_JSON_RESPONSE_BYTES) => res,
        };
        let body: serde_json::Value = match read_res {
            Ok(val) => {
                if let Some(m) = pending.take() {
                    m.record(IntegrationOutcome::Success);
                }
                val
            }
            Err(err) => {
                if let Some(m) = pending.take() {
                    m.record(outcome_for_body_error(&err));
                }
                return Err(err);
            }
        };

        let page_items = body
            .get("Items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let page_count = page_items.len();

        for entry in page_items {
            let Some(server_path) = entry
                .get("Path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !is_strm_path(server_path) {
                continue;
            }
            let item_id = entry
                .get("Id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let name = entry
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let mapped_local_path = map_server_path_to_local(server_path, srv);
            items.push(IndexedServerStrmItem {
                item_id,
                name,
                server_path: server_path.to_string(),
                mapped_local_path,
            });
        }

        let total_record_count = body
            .get("TotalRecordCount")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);
        start_index += page_count;
        if page_count < AUDIT_PAGE_SIZE
            || total_record_count.is_some_and(|total| start_index >= total)
        {
            break;
        }
    }

    Ok(items)
}
