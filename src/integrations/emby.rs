pub use crate::models::EmbyLibraryBrief;
use crate::models::{DownstreamChangeEvent, EmbyServerConfig};
use crate::outbound::truncate_body_for_log;
use crate::path_utils::parent_slash_path;
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::time::Duration;

use super::emby_dashboard::parse_virtual_folders;
use super::events::{optimize_deep_refresh_paths, optimize_downstream_events};
use super::http::{join_url, normalize_base_url};
use super::mapping::apply_prefix_rules;
use super::IntegrationDispatcher;

pub(super) const MAX_CONCURRENT_EMBY_SERVERS: usize = 8;
const MAX_CONCURRENT_EMBY_DEEP_REFRESHES: usize = 4;
const MAX_CONCURRENT_EMBY_ITEM_REFRESHES: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyTestResult {
    pub server_name: String,
    pub version: String,
    pub operating_system: String,
    pub libraries: Vec<EmbyLibraryBrief>,
}

pub(super) struct EmbyClient<'a> {
    dispatcher: &'a IntegrationDispatcher,
    base: &'a str,
    api_key: &'a str,
}

impl<'a> EmbyClient<'a> {
    pub(super) fn from_server(
        dispatcher: &'a IntegrationDispatcher,
        srv: &'a EmbyServerConfig,
    ) -> Self {
        Self {
            dispatcher,
            base: normalize_base_url(&srv.host),
            api_key: srv.api_key.trim(),
        }
    }

    pub(super) fn base(&self) -> &'a str {
        self.base
    }

    pub(super) fn validated_url(&self, path: &str) -> Result<String> {
        let url = join_url(self.base, path);
        self.dispatcher.validate_outbound_url(&url)?;
        Ok(url)
    }

    pub(super) async fn get(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<reqwest::Response> {
        let url = self.validated_url(path)?;
        let mut req = self
            .dispatcher
            .lan_client
            .get(&url)
            .query(&[("api_key", self.api_key)]);
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        Ok(req.send().await.map_err(|e| e.without_url())?)
    }

    pub(super) async fn get_json_opt<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Duration,
    ) -> Option<T> {
        let resp = self.get(path, extra_query, Some(timeout)).await.ok()?;
        resp.status()
            .is_success()
            .then_some(resp)?
            .json()
            .await
            .ok()
    }

    pub(super) async fn post_json(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<reqwest::Response> {
        let url = self.validated_url(path)?;
        Ok(self
            .dispatcher
            .lan_client
            .post(&url)
            .query(&[("api_key", self.api_key)])
            .json(body)
            .send()
            .await
            .map_err(|e| e.without_url())?)
    }

    pub(super) async fn post_empty(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
    ) -> Result<reqwest::Response> {
        let url = self.validated_url(path)?;
        let mut req = self
            .dispatcher
            .lan_client
            .post(&url)
            .query(&[("api_key", self.api_key)]);
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        Ok(req.send().await.map_err(|e| e.without_url())?)
    }
}

pub(super) async fn test_emby_server(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
) -> Result<EmbyTestResult> {
    let client = EmbyClient::from_server(dispatcher, srv);
    if client.base.is_empty() || client.api_key.is_empty() {
        bail!("请先填写 Emby 地址与 API Key");
    }
    let info_resp = client
        .get("/emby/System/Info", &[], Some(Duration::from_secs(15)))
        .await?;
    let info_status = info_resp.status();
    if !info_status.is_success() {
        let txt = info_resp.text().await.unwrap_or_default();
        tracing::warn!(
            server_name = %srv.name,
            status = info_status.as_u16(),
            body_snippet = %truncate_body_for_log(&txt, 256),
            "Emby System/Info test returned non-success status"
        );
        bail!("连接 Emby 失败 (HTTP {})", info_status.as_u16());
    }
    let info: serde_json::Value = info_resp.json().await.map_err(|e| e.without_url())?;
    let server_name = info
        .get("ServerName")
        .and_then(|v| v.as_str())
        .unwrap_or("Emby")
        .to_string();
    let version = info
        .get("Version")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let operating_system = info
        .get("OperatingSystemDisplayName")
        .or_else(|| info.get("OperatingSystem"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    let libraries = match client
        .get(
            "/emby/Library/VirtualFolders",
            &[],
            Some(Duration::from_secs(15)),
        )
        .await
    {
        Ok(vf_resp) => vf_resp
            .json::<Vec<serde_json::Value>>()
            .await
            .map(|arr| parse_virtual_folders(arr).0)
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };

    Ok(EmbyTestResult {
        server_name,
        version,
        operating_system,
        libraries,
    })
}

fn build_server_change_job(
    srv: &EmbyServerConfig,
    optimized: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Option<(EmbyServerConfig, Vec<serde_json::Value>, Vec<String>)> {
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

    let optimized_deep = optimize_deep_refresh_paths(&deep_refresh_paths, &mapped_protected);
    if updates.is_empty() && optimized_deep.is_empty() {
        return None;
    }
    Some((srv.clone(), updates, optimized_deep))
}

pub(super) async fn notify_emby_changes(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    events: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Vec<String> {
    if events.is_empty() {
        return Vec::new();
    }
    let optimized = optimize_downstream_events(events, protected_roots);
    notify_emby_changes_preoptimized(
        dispatcher,
        servers,
        &optimized,
        events.len(),
        protected_roots,
    )
    .await
}

pub(super) async fn notify_emby_changes_preoptimized(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    optimized: &[DownstreamChangeEvent],
    raw_event_count: usize,
    protected_roots: &[String],
) -> Vec<String> {
    if optimized.is_empty() {
        return Vec::new();
    }

    let server_jobs: Vec<_> = servers
        .iter()
        .filter(|s| s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty())
        .filter_map(|srv| build_server_change_job(srv, optimized, protected_roots))
        .collect();
    let mut per_server_logs: Vec<(usize, Vec<String>)> =
        stream::iter(server_jobs.into_iter().enumerate())
            .map(|(srv_idx, (srv, updates, optimized_deep))| async move {
                let mut srv_logs = Vec::new();
                if srv.time_delay > 0 {
                    tokio::time::sleep(Duration::from_secs(srv.time_delay.min(60))).await;
                }
                let client = EmbyClient::from_server(dispatcher, &srv);
                if !updates.is_empty() {
                    if let Err(e) = client.validated_url("/emby/Library/Media/Updated") {
                        srv_logs.push(format!("Emby [{}] URL 校验失败: {}", srv.name, e));
                        return (srv_idx, srv_logs);
                    }
                    match client
                        .post_json(
                            "/emby/Library/Media/Updated",
                            &json!({ "Updates": updates }),
                        )
                        .await
                    {
                        Ok(r) if r.status().is_success() => srv_logs.push(format!(
                            "Emby [{}] 已通知扫库 ({} 条变更 / 原始 {} 条, 延迟 {}s)",
                            srv.name,
                            updates.len(),
                            raw_event_count,
                            srv.time_delay
                        )),
                        Ok(r) => srv_logs.push(format!("Emby [{}] HTTP {}", srv.name, r.status())),
                        Err(e) => srv_logs.push(format!("Emby [{}] 异常: {}", srv.name, e)),
                    }
                }
                if !optimized_deep.is_empty() {
                    let srv_ref = &srv;
                    let mut deep_logs: Vec<(usize, Option<String>)> =
                        stream::iter(optimized_deep.into_iter().enumerate())
                            .map(|(deep_idx, p)| async move {
                                let res = force_refresh_single_server(
                                    dispatcher, srv_ref, &p, true, false,
                                )
                                .await
                                .ok();
                                (deep_idx, res)
                            })
                            .buffer_unordered(MAX_CONCURRENT_EMBY_DEEP_REFRESHES)
                            .collect()
                            .await;
                    deep_logs.sort_by_key(|(idx, _)| *idx);
                    srv_logs.extend(deep_logs.into_iter().filter_map(|(_, msg)| msg));
                }
                (srv_idx, srv_logs)
            })
            .buffer_unordered(MAX_CONCURRENT_EMBY_SERVERS)
            .collect()
            .await;

    per_server_logs.sort_by_key(|(idx, _)| *idx);
    per_server_logs
        .into_iter()
        .flat_map(|(_, srv_logs)| srv_logs)
        .collect()
}

pub(super) async fn manual_force_refresh_emby(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    server_id: Option<&str>,
    target_path: &str,
    replace_all_metadata: bool,
    replace_all_images: bool,
) -> Result<Vec<String>> {
    let active: Vec<EmbyServerConfig> = servers
        .iter()
        .filter(|s| s.enabled && !s.host.trim().is_empty() && server_id.is_none_or(|id| id == s.id))
        .cloned()
        .collect();
    if active.is_empty() {
        bail!("未找到已启用的 Emby 服务器配置，请先在「Emby 媒体库插件」页启用并保存");
    }
    let outcomes: Vec<Result<String>> = stream::iter(active)
        .map(|srv| async move {
            let mapped = apply_prefix_rules(target_path, &srv.path_mappings);
            force_refresh_single_server(
                dispatcher,
                &srv,
                &mapped,
                replace_all_images,
                replace_all_metadata,
            )
            .await
        })
        .buffered(MAX_CONCURRENT_EMBY_SERVERS)
        .collect()
        .await;
    outcomes.into_iter().collect()
}

async fn force_refresh_single_server(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    emby_path: &str,
    replace_images: bool,
    replace_metadata: bool,
) -> Result<String> {
    let client = EmbyClient::from_server(dispatcher, srv);
    let resp = client
        .get(
            "/emby/Items",
            &[
                ("Recursive", "true"),
                ("Path", emby_path),
                ("Fields", "Path"),
            ],
            None,
        )
        .await?;

    if resp.status().is_success() {
        let item_ids: Vec<String> = resp
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.get("Items").and_then(|x| x.as_array()).cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|it| it.get("Id").and_then(|v| v.as_str()).map(String::from))
            .collect();
        if !item_ids.is_empty() {
            let client_ref = &client;
            let meta_flag = if replace_metadata { "true" } else { "false" };
            let img_flag = if replace_images { "true" } else { "false" };
            let outcomes: Vec<Result<Option<String>>> = stream::iter(item_ids)
                .map(|id| async move {
                    let path = format!("/emby/Items/{}/Refresh", id);
                    let r = client_ref
                        .post_empty(
                            &path,
                            &[
                                ("Recursive", "true"),
                                ("MetadataRefreshMode", "FullRefresh"),
                                ("ImageRefreshMode", "FullRefresh"),
                                ("ReplaceAllMetadata", meta_flag),
                                ("ReplaceAllImages", img_flag),
                            ],
                        )
                        .await?;
                    Ok(r.status().is_success().then_some(id))
                })
                .buffered(MAX_CONCURRENT_EMBY_ITEM_REFRESHES)
                .collect()
                .await;
            let mut refreshed_ids = Vec::new();
            for outcome in outcomes {
                if let Some(id) = outcome? {
                    refreshed_ids.push(id);
                }
            }
            if !refreshed_ids.is_empty() {
                return Ok(format!(
                    "Emby [{}] 深度刷新成功 ItemId=[{}] 路径='{}'",
                    srv.name,
                    refreshed_ids.join(","),
                    emby_path
                ));
            }
        }
    }

    let r = client
        .post_json(
            "/emby/Library/Media/Updated",
            &json!({ "Updates": [{ "Path": emby_path, "UpdateType": "Modified" }] }),
        )
        .await?;
    if !r.status().is_success() {
        let status = r.status();
        let body = r.text().await.unwrap_or_default();
        tracing::warn!(
            server_name = %srv.name,
            status = status.as_u16(),
            body_snippet = %truncate_body_for_log(&body, 256),
            "Emby /Library/Media/Updated returned non-success status"
        );
        bail!("Emby [{}] 刷新失败 (HTTP {})", srv.name, status.as_u16());
    }
    Ok(format!(
        "Emby [{}] 已通过 /Library/Media/Updated 触发局部扫描 '{}'",
        srv.name, emby_path
    ))
}
