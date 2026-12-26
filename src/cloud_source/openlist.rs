use super::throttle::{DriveRateLimiter, RateLimiterRegistry};
use super::{BoxFuture, CloudSourceProvider, SourceTestResult, TreePullRequest, TreePullResult};
use crate::integrations::IntegrationDispatcher;
use crate::job_control::JobControl;
use crate::models::{
    normalize_openlist_remote_path, CloudNode, CloudProviderType, DriveRecord, OpenListSourceConfig,
};
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use chrono::DateTime;
use futures::StreamExt;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const TEST_TIMEOUT_SECS: u64 = 15;
const LIST_TIMEOUT_SECS: u64 = 30;
const DOWNLOAD_TIMEOUT_SECS: u64 = 120;
const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;
const MAX_META_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;
const MAX_RATE_LIMIT_RETRIES: usize = 4;

/// Generates a deterministic, collision-resistant `CloudNode.id` for an OpenList entry
/// from `(drive_id, normalized_remote_path)` so IDs stay stable across pulls and never
/// collide with Google Drive IDs.
pub fn openlist_node_id(drive_id: &str, remote_path: &str) -> String {
    let norm = normalize_openlist_remote_path(remote_path);
    let mut hasher = Sha256::new();
    hasher.update(drive_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(norm.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(19);
    hex.push_str("ol:");
    for b in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{:02x}", b);
    }
    hex
}

fn join_openlist_url(host: &str, api_path: &str) -> String {
    let base = host.trim().trim_end_matches('/');
    let suffix = if api_path.starts_with('/') {
        api_path.to_string()
    } else {
        format!("/{}", api_path)
    };
    format!("{}{}", base, suffix)
}

fn join_remote_child_path(parent_path: &str, name: &str) -> String {
    let clean_name = name.trim().trim_matches('/');
    let norm_parent = normalize_openlist_remote_path(parent_path);
    if norm_parent == "/" {
        format!("/{}", clean_name)
    } else {
        format!("{}/{}", norm_parent, clean_name)
    }
}

fn parse_rfc3339_epoch(raw: Option<&str>) -> i64 {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|dt| dt.timestamp())
        .unwrap_or(0)
}

fn parse_retry_after_header(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    let secs: u64 = raw.trim().parse().ok()?;
    Some(Duration::from_secs(
        secs.min(super::throttle::MAX_BACKOFF_SECS),
    ))
}

fn is_openlist_rate_limit(code: i64, message: &str) -> bool {
    if code == 429 {
        return true;
    }
    let lower = message.to_ascii_lowercase();
    lower.contains("too many requests")
        || lower.contains("rate limit")
        || lower.contains("ratelimit")
        || lower.contains("qps")
        || message.contains("频繁")
        || message.contains("限流")
}

fn is_openlist_auth_error(code: i64, message: &str) -> bool {
    if code == 401 || code == 403 {
        return true;
    }
    let lower = message.to_ascii_lowercase();
    lower.contains("unauthorized")
        || lower.contains("token is expired")
        || lower.contains("invalid token")
        || lower.contains("forbidden")
}

#[derive(Deserialize)]
struct OpenListEnvelope<T> {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    message: String,
    data: Option<T>,
}

#[derive(Deserialize)]
struct OpenListListData {
    #[serde(default)]
    content: Option<Vec<OpenListFsEntry>>,
    #[serde(default)]
    total: usize,
}

#[derive(Deserialize)]
struct OpenListFsEntry {
    name: String,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    is_dir: bool,
    #[serde(default)]
    modified: Option<String>,
    #[serde(default)]
    hash_info: Option<serde_json::Value>,
}

impl OpenListFsEntry {
    fn md5_checksum(&self) -> String {
        self.hash_info
            .as_ref()
            .and_then(|v| v.get("md5").or_else(|| v.get("sha1")))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string()
    }
}

#[derive(Deserialize)]
struct OpenListGetData {
    #[serde(default)]
    raw_url: String,
}

/// Snapshot of previously persisted `gd_nodes` for a drive, enabling directory timestamp
/// pruning during incremental OpenList tree pulls.
#[derive(Default)]
pub struct OpenListCachedTree {
    by_id: HashMap<String, CloudNode>,
    children_by_parent: HashMap<String, Vec<String>>,
}

impl OpenListCachedTree {
    pub fn from_nodes(nodes: Vec<CloudNode>) -> Self {
        let mut by_id = HashMap::with_capacity(nodes.len());
        let mut children_by_parent: HashMap<String, Vec<String>> = HashMap::new();
        for node in nodes {
            if node.trashed {
                continue;
            }
            children_by_parent
                .entry(node.parent_id.clone())
                .or_default()
                .push(node.id.clone());
            by_id.insert(node.id.clone(), node);
        }
        Self {
            by_id,
            children_by_parent,
        }
    }

    pub fn can_prune_dir(&self, dir_id: &str, remote_modified: i64) -> bool {
        if remote_modified <= 0 {
            return false;
        }
        let Some(cached) = self.by_id.get(dir_id) else {
            return false;
        };
        cached.is_dir
            && cached.modified_time == remote_modified
            && self.children_by_parent.contains_key(dir_id)
    }

    pub fn collect_descendants(
        &self,
        dir_id: &str,
        out: &mut Vec<CloudNode>,
        seen: &mut HashSet<String>,
    ) {
        let mut queue = VecDeque::new();
        queue.push_back(dir_id.to_string());
        while let Some(parent) = queue.pop_front() {
            if let Some(child_ids) = self.children_by_parent.get(&parent) {
                for cid in child_ids {
                    if !seen.insert(cid.clone()) {
                        continue;
                    }
                    if let Some(node) = self.by_id.get(cid) {
                        out.push(node.clone());
                        if node.is_dir {
                            queue.push_back(cid.clone());
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct OpenListProvider {
    dispatcher: IntegrationDispatcher,
    limiters: Arc<RateLimiterRegistry>,
}

impl OpenListProvider {
    pub fn new(dispatcher: IntegrationDispatcher, limiters: Arc<RateLimiterRegistry>) -> Self {
        Self {
            dispatcher,
            limiters,
        }
    }

    /// Validates an OpenList/Alist configuration by calling `/api/public/settings` and a
    /// single-page `/api/fs/list` request on `root_path` with `refresh: false`.
    pub async fn test_connection_config(
        &self,
        raw_cfg: &OpenListSourceConfig,
    ) -> Result<SourceTestResult> {
        let cfg = raw_cfg.sanitized();
        if cfg.host.is_empty() {
            bail!("请填写 OpenList / Alist 服务地址");
        }

        let settings_url = join_openlist_url(&cfg.host, "/api/public/settings");
        self.dispatcher
            .validate_openlist_url(&settings_url)
            .map_err(|e| anyhow!("OpenList 服务地址校验失败: {}", e))?;

        let settings_resp = self
            .dispatcher
            .lan_client
            .get(&settings_url)
            .timeout(Duration::from_secs(TEST_TIMEOUT_SECS))
            .send()
            .await
            .map_err(|e| anyhow!("OpenList 连接失败: {}", e.without_url()))?;

        let settings_status = settings_resp.status();
        let settings_bytes = read_bounded_bytes(settings_resp, MAX_JSON_BYTES).await?;
        if !settings_status.is_success() {
            let snippet = cfg.redact_secrets_in(&truncate_body_for_log(
                &String::from_utf8_lossy(&settings_bytes),
                200,
            ));
            tracing::warn!(
                status = settings_status.as_u16(),
                body_snippet = %snippet,
                "OpenList /api/public/settings returned non-success status"
            );
            bail!("OpenList 服务探测失败 (HTTP {})", settings_status.as_u16());
        }

        let settings_val: serde_json::Value = serde_json::from_slice(&settings_bytes)
            .map_err(|e| anyhow!("OpenList settings 响应解析失败: {}", e))?;
        let settings_code = settings_val
            .get("code")
            .and_then(|v| v.as_i64())
            .unwrap_or(200);
        if settings_code != 200 {
            let safe_msg = cfg.redact_secrets_in(
                settings_val
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown error"),
            );
            bail!(
                "OpenList /api/public/settings 返回错误 (code {}): {}",
                settings_code,
                truncate_body_for_log(&safe_msg, 128)
            );
        }
        let version = settings_val
            .pointer("/data/version")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();

        let list_url = join_openlist_url(&cfg.host, "/api/fs/list");
        self.dispatcher
            .validate_openlist_url(&list_url)
            .map_err(|e| anyhow!("OpenList 接口地址校验失败: {}", e))?;

        let root_path = cfg.normalized_root_path();
        let payload = json!({
            "path": root_path,
            "password": cfg.password,
            "page": 1,
            "per_page": 1,
            "refresh": false
        });
        let mut req = self
            .dispatcher
            .lan_client
            .post(&list_url)
            .timeout(Duration::from_secs(TEST_TIMEOUT_SECS))
            .json(&payload);
        if !cfg.token.is_empty() {
            req = req.header("Authorization", &cfg.token);
        }
        let list_resp = req
            .send()
            .await
            .map_err(|e| anyhow!("OpenList 目录列表测试失败: {}", e.without_url()))?;
        let list_status = list_resp.status();
        let list_bytes = read_bounded_bytes(list_resp, MAX_JSON_BYTES).await?;
        if list_status.as_u16() == 401 || list_status.as_u16() == 403 {
            bail!(
                "OpenList 认证失败 (HTTP {})，请检查访问令牌 Token 或目录密码",
                list_status.as_u16()
            );
        }
        if !list_status.is_success() {
            bail!("OpenList 目录列表测试失败 (HTTP {})", list_status.as_u16());
        }
        let env: OpenListEnvelope<OpenListListData> = serde_json::from_slice(&list_bytes)
            .map_err(|e| anyhow!("OpenList /api/fs/list 响应解析失败: {}", e))?;
        if env.code != 200 {
            let safe_msg = cfg.redact_secrets_in(&truncate_body_for_log(&env.message, 128));
            if is_openlist_auth_error(env.code, &env.message) {
                bail!("OpenList 认证失败 (code {}): {}", env.code, safe_msg);
            }
            bail!(
                "OpenList 路径 '{}' 访问失败 (code {}): {}",
                root_path,
                env.code,
                safe_msg
            );
        }
        let sample_entries = env
            .data
            .map(|d| d.total.max(d.content.map_or(0, |c| c.len())))
            .unwrap_or(0);

        Ok(SourceTestResult {
            ok: true,
            provider_type: CloudProviderType::OpenList,
            version: version.clone(),
            root_path: root_path.clone(),
            sample_entries,
            message: format!(
                "OpenList 连接成功（版本: {}，根路径 '{}' 共 {} 项）",
                version, root_path, sample_entries
            ),
        })
    }

    async fn fetch_list_page(
        &self,
        list_url: &str,
        cfg: &OpenListSourceConfig,
        remote_path: &str,
        page: usize,
        limiter: &DriveRateLimiter,
        control: Option<&JobControl>,
    ) -> Result<Option<OpenListListData>> {
        let payload = json!({
            "path": remote_path,
            "password": cfg.password,
            "page": page,
            "per_page": cfg.per_page,
            "refresh": cfg.force_refresh
        });

        for attempt in 0..=MAX_RATE_LIMIT_RETRIES {
            if !limiter.acquire(control).await {
                return Ok(None);
            }
            let mut req = self
                .dispatcher
                .lan_client
                .post(list_url)
                .timeout(Duration::from_secs(LIST_TIMEOUT_SECS))
                .json(&payload);
            if !cfg.token.is_empty() {
                req = req.header("Authorization", &cfg.token);
            }

            let resp = if let Some(ctrl) = control {
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => return Ok(None),
                    res = req.send() => res.map_err(|e| anyhow!("OpenList 请求失败: {}", e.without_url()))?,
                }
            } else {
                req.send()
                    .await
                    .map_err(|e| anyhow!("OpenList 请求失败: {}", e.without_url()))?
            };

            let status = resp.status();
            let retry_after = parse_retry_after_header(resp.headers());
            let body_bytes = read_bounded_bytes(resp, MAX_JSON_BYTES).await?;

            if status.as_u16() == 429 {
                if attempt >= MAX_RATE_LIMIT_RETRIES {
                    bail!(
                        "OpenList 在路径 '{}' 连续触发 HTTP 429 限流，已中止拉取以保护上游账号",
                        remote_path
                    );
                }
                if !limiter
                    .backoff_on_rate_limit(attempt, retry_after, control)
                    .await
                {
                    return Ok(None);
                }
                continue;
            }
            if status.as_u16() == 401 || status.as_u16() == 403 {
                bail!(
                    "OpenList 认证失败 (HTTP {})，请检查令牌或密码",
                    status.as_u16()
                );
            }
            if !status.is_success() {
                bail!(
                    "OpenList /api/fs/list 在路径 '{}' 返回 HTTP {}",
                    remote_path,
                    status.as_u16()
                );
            }

            let env: OpenListEnvelope<OpenListListData> = serde_json::from_slice(&body_bytes)
                .map_err(|e| anyhow!("OpenList /api/fs/list 响应解析失败: {}", e))?;
            if env.code != 200 {
                let safe_msg = cfg.redact_secrets_in(&truncate_body_for_log(&env.message, 128));
                if is_openlist_rate_limit(env.code, &env.message) {
                    if attempt >= MAX_RATE_LIMIT_RETRIES {
                        bail!(
                            "OpenList 在路径 '{}' 连续触发上游限流 (code {}): {}",
                            remote_path,
                            env.code,
                            safe_msg
                        );
                    }
                    if !limiter
                        .backoff_on_rate_limit(attempt, retry_after, control)
                        .await
                    {
                        return Ok(None);
                    }
                    continue;
                }
                if is_openlist_auth_error(env.code, &env.message) {
                    bail!("OpenList 认证失败 (code {}): {}", env.code, safe_msg);
                }
                bail!(
                    "OpenList 在路径 '{}' 返回错误 (code {}): {}",
                    remote_path,
                    env.code,
                    safe_msg
                );
            }
            return Ok(Some(env.data.unwrap_or(OpenListListData {
                content: None,
                total: 0,
            })));
        }

        unreachable!("rate limit retry loop always returns")
    }
}

impl CloudSourceProvider for OpenListProvider {
    fn provider_type(&self) -> CloudProviderType {
        CloudProviderType::OpenList
    }

    fn test_connection<'a>(
        &'a self,
        drive: &'a DriveRecord,
    ) -> BoxFuture<'a, Result<SourceTestResult>> {
        Box::pin(async move {
            let cfg = drive.parse_openlist_config()?;
            self.test_connection_config(&cfg).await
        })
    }

    fn pull_tree<'a>(
        &'a self,
        req: TreePullRequest<'a>,
    ) -> BoxFuture<'a, Result<Option<TreePullResult>>> {
        Box::pin(async move {
            let cfg = req.drive.parse_openlist_config()?;
            if cfg.host.is_empty() {
                bail!("OpenList 网盘 '{}' 未配置服务地址", req.drive.drive_name);
            }

            let list_url = join_openlist_url(&cfg.host, "/api/fs/list");
            self.dispatcher
                .validate_openlist_url(&list_url)
                .map_err(|e| anyhow!("OpenList 服务地址校验失败: {}", e))?;

            let limiter = self.limiters.for_drive(
                &req.drive.drive_id,
                cfg.qps_limit,
                cfg.jitter_min_ms,
                cfg.jitter_max_ms,
            );
            let ctrl_ref = req.control.as_deref();
            let cached_tree = req.openlist_cached_tree.unwrap_or_default();
            let allow_prune = cfg.prune_unchanged_dirs && !cfg.force_refresh;

            let root_path = cfg.normalized_root_path();
            let mut nodes: Vec<CloudNode> = Vec::new();
            let mut seen_ids: HashSet<String> = HashSet::new();
            let mut queue: VecDeque<(String, String, usize)> = VecDeque::new();
            queue.push_back((root_path, req.drive.drive_id.clone(), 0));

            let mut pages_fetched: usize = 0;
            let mut pruned_dirs: usize = 0;

            while let Some((dir_path, parent_id, depth)) = queue.pop_front() {
                if let Some(ctrl) = ctrl_ref {
                    if ctrl.wait_if_paused_or_cancelled().await {
                        return Ok(None);
                    }
                }

                let mut page = 1usize;
                let mut fetched_in_dir = 0usize;
                loop {
                    let Some(list_data) = self
                        .fetch_list_page(&list_url, &cfg, &dir_path, page, &limiter, ctrl_ref)
                        .await?
                    else {
                        return Ok(None);
                    };
                    pages_fetched += 1;

                    let entries = list_data.content.unwrap_or_default();
                    let batch_len = entries.len();
                    fetched_in_dir += batch_len;

                    for entry in entries {
                        let name = entry.name.trim();
                        if name.is_empty()
                            || name == "."
                            || name == ".."
                            || name.contains('/')
                            || name.contains('\\')
                            || name.chars().any(|c| c.is_control())
                        {
                            tracing::warn!(
                                drive_id = %req.drive.drive_id,
                                parent = %dir_path,
                                "Skipping OpenList entry with unsafe name"
                            );
                            continue;
                        }
                        let child_remote_path = join_remote_child_path(&dir_path, name);
                        let node_id = openlist_node_id(&req.drive.drive_id, &child_remote_path);
                        if !seen_ids.insert(node_id.clone()) {
                            continue;
                        }
                        let modified_time = parse_rfc3339_epoch(entry.modified.as_deref());
                        let mime_type = if entry.is_dir {
                            FOLDER_MIME.to_string()
                        } else {
                            mime_guess::from_path(name)
                                .first_or_octet_stream()
                                .to_string()
                        };

                        nodes.push(CloudNode {
                            id: node_id.clone(),
                            drive_id: req.drive.drive_id.clone(),
                            parent_id: parent_id.clone(),
                            name: name.to_string(),
                            mime_type,
                            is_dir: entry.is_dir,
                            size: if entry.is_dir { 0 } else { entry.size.max(0) },
                            md5_checksum: if entry.is_dir {
                                String::new()
                            } else {
                                entry.md5_checksum()
                            },
                            modified_time,
                            shortcut_target_id: String::new(),
                            shortcut_target_mime: String::new(),
                            trashed: false,
                        });

                        if entry.is_dir && depth + 1 < cfg.max_depth {
                            if allow_prune && cached_tree.can_prune_dir(&node_id, modified_time) {
                                pruned_dirs += 1;
                                cached_tree.collect_descendants(
                                    &node_id,
                                    &mut nodes,
                                    &mut seen_ids,
                                );
                            } else {
                                queue.push_back((child_remote_path, node_id, depth + 1));
                            }
                        }
                    }

                    if let Some(ref cb) = req.on_progress {
                        cb(pages_fetched, nodes.len(), 1, false);
                    }

                    let reached_end = batch_len == 0
                        || batch_len < cfg.per_page
                        || (list_data.total > 0 && fetched_in_dir >= list_data.total);
                    if reached_end {
                        break;
                    }
                    page += 1;
                }
            }

            if pruned_dirs > 0 {
                if let Some(ref log_cb) = req.on_log {
                    log_cb(format!(
                        "OpenList 目录时间戳剪枝跳过 {} 个未变更子目录",
                        pruned_dirs
                    ));
                }
            }

            Ok(Some(TreePullResult {
                start_token: String::new(),
                nodes,
                calibrated_workers: None,
                calibration_finalized: false,
            }))
        })
    }

    fn download_file_to_path<'a>(
        &'a self,
        drive: &'a DriveRecord,
        remote_path: &'a str,
        dst: &'a Path,
        control: Option<Arc<JobControl>>,
    ) -> BoxFuture<'a, Result<u64>> {
        Box::pin(async move {
            let cfg = drive.parse_openlist_config()?;
            if cfg.host.is_empty() {
                bail!("OpenList 网盘 '{}' 未配置服务地址", drive.drive_name);
            }
            let ctrl_ref = control.as_deref();
            if let Some(ctrl) = ctrl_ref {
                if ctrl.wait_if_paused_or_cancelled().await {
                    bail!("任务已取消");
                }
            }

            let root = cfg.normalized_root_path();
            let norm_rel = normalize_openlist_remote_path(remote_path);
            let full_remote = if root == "/" {
                norm_rel
            } else if norm_rel == "/" {
                root
            } else {
                format!("{}{}", root, norm_rel)
            };

            let get_url = join_openlist_url(&cfg.host, "/api/fs/get");
            self.dispatcher
                .validate_openlist_url(&get_url)
                .map_err(|e| anyhow!("OpenList 下载地址校验失败: {}", e))?;

            let limiter = self.limiters.for_drive(
                &drive.drive_id,
                cfg.qps_limit,
                cfg.jitter_min_ms,
                cfg.jitter_max_ms,
            );
            if !limiter.acquire(ctrl_ref).await {
                bail!("任务已取消");
            }

            let payload = json!({
                "path": full_remote,
                "password": cfg.password
            });
            let mut req = self
                .dispatcher
                .lan_client
                .post(&get_url)
                .timeout(Duration::from_secs(LIST_TIMEOUT_SECS))
                .json(&payload);
            if !cfg.token.is_empty() {
                req = req.header("Authorization", &cfg.token);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| anyhow!("OpenList 获取下载链接失败: {}", e.without_url()))?;
            let status = resp.status();
            let bytes = read_bounded_bytes(resp, MAX_JSON_BYTES).await?;
            if !status.is_success() {
                bail!("OpenList /api/fs/get 返回 HTTP {}", status.as_u16());
            }
            let env: OpenListEnvelope<OpenListGetData> = serde_json::from_slice(&bytes)
                .map_err(|e| anyhow!("OpenList /api/fs/get 响应解析失败: {}", e))?;
            if env.code != 200 {
                let safe_msg = cfg.redact_secrets_in(&truncate_body_for_log(&env.message, 128));
                bail!(
                    "OpenList 获取文件信息失败 (code {}): {}",
                    env.code,
                    safe_msg
                );
            }

            let raw_url = env
                .data
                .map(|d| d.raw_url.trim().to_string())
                .unwrap_or_default();
            let download_url = if !raw_url.is_empty() {
                if raw_url.starts_with('/') {
                    join_openlist_url(&cfg.host, &raw_url)
                } else {
                    raw_url
                }
            } else {
                let encoded = crate::strm::encode_url_path_preserving_slashes(&full_remote);
                join_openlist_url(&cfg.host, &format!("/d{}", encoded))
            };

            self.dispatcher
                .validate_openlist_url(&download_url)
                .map_err(|e| anyhow!("OpenList 文件直链校验失败: {}", e))?;

            let mut dl_req = self
                .dispatcher
                .lan_client
                .get(&download_url)
                .timeout(Duration::from_secs(DOWNLOAD_TIMEOUT_SECS));
            if crate::outbound::http_origin_matches(&download_url, &cfg.host)
                && !cfg.token.is_empty()
            {
                dl_req = dl_req.header("Authorization", &cfg.token);
            }
            let dl_resp = dl_req
                .send()
                .await
                .map_err(|e| anyhow!("OpenList 下载文件失败: {}", e.without_url()))?;
            if !dl_resp.status().is_success() {
                bail!("OpenList 下载文件返回 HTTP {}", dl_resp.status().as_u16());
            }

            if let Some(parent) = dst.parent() {
                crate::path_utils::create_dir_all_inheriting_perms_async(parent).await?;
            }
            let mut file = tokio::fs::File::create(dst).await?;
            let mut stream = dl_resp.bytes_stream();
            let mut written: u64 = 0;

            while let Some(chunk_res) = stream.next().await {
                if let Some(ctrl) = ctrl_ref {
                    if ctrl.is_cancelled() {
                        drop(file);
                        let _ = tokio::fs::remove_file(dst).await;
                        bail!("任务已取消");
                    }
                }
                let chunk = chunk_res.map_err(|e| anyhow!("OpenList 流式读取失败: {}", e))?;
                written = written.saturating_add(chunk.len() as u64);
                if written > MAX_META_DOWNLOAD_BYTES {
                    drop(file);
                    let _ = tokio::fs::remove_file(dst).await;
                    bail!("OpenList 元数据文件超过最大允许体积 (64 MiB)");
                }
                file.write_all(&chunk).await?;
            }
            file.flush().await?;
            Ok(written)
        })
    }
}

async fn read_bounded_bytes(resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>> {
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| anyhow!("读取响应体失败: {}", e.without_url()))?;
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            bail!("响应体超过最大允许大小 ({} bytes)", max_bytes);
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::get, routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn test_dispatcher_allowing_loopback() -> IntegrationDispatcher {
        IntegrationDispatcher::new_with_policy(false, &[]).expect("dispatcher")
    }

    fn sample_openlist_drive(host: &str, root_path: &str) -> DriveRecord {
        let cfg = OpenListSourceConfig {
            host: host.to_string(),
            token: "secret-openlist-token".to_string(),
            root_path: root_path.to_string(),
            password: "secret-dir-password".to_string(),
            qps_limit: 20.0,
            jitter_min_ms: 0,
            jitter_max_ms: 0,
            per_page: 2,
            max_depth: 6,
            force_refresh: false,
            prune_unchanged_dirs: true,
        };
        DriveRecord {
            drive_id: "ol-test-drive".to_string(),
            account_id: String::new(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "115盘".to_string(),
            remark: String::new(),
            is_team_drive: false,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: CloudProviderType::OpenList,
            provider_config_json: serde_json::to_string(&cfg).unwrap(),
        }
    }

    #[test]
    fn test_openlist_node_id_is_deterministic_and_prefixed() {
        let id1 = openlist_node_id("drv-1", "/Movies//Avatar.mkv");
        let id2 = openlist_node_id("drv-1", "Movies/Avatar.mkv/");
        let id3 = openlist_node_id("drv-2", "/Movies/Avatar.mkv");
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
        assert!(id1.starts_with("ol:"));
        assert_eq!(id1.len(), 19);
    }

    #[tokio::test]
    async fn test_openlist_ssrf_blocks_private_host_when_enabled() {
        let dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).expect("dispatcher");
        let provider = OpenListProvider::new(dispatcher, Arc::new(RateLimiterRegistry::new()));
        let cfg = OpenListSourceConfig {
            host: "http://127.0.0.1:5244".to_string(),
            ..Default::default()
        };
        let err = provider.test_connection_config(&cfg).await.unwrap_err();
        assert!(
            format!("{:#}", err).contains("校验失败"),
            "expected SSRF validation error, got: {:#}",
            err
        );
    }

    #[tokio::test]
    async fn test_openlist_test_connection_and_tree_pull_with_pruning() {
        let movies_list_calls = Arc::new(AtomicUsize::new(0));
        let movies_list_calls_srv = Arc::clone(&movies_list_calls);

        let app = Router::new()
            .route(
                "/api/public/settings",
                get(|| async {
                    Json(json!({
                        "code": 200,
                        "message": "success",
                        "data": { "version": "v3.40.0" }
                    }))
                }),
            )
            .route(
                "/api/fs/list",
                post(move |Json(body): Json<serde_json::Value>| {
                    let movies_calls = Arc::clone(&movies_list_calls_srv);
                    async move {
                        let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("/");
                        let page = body.get("page").and_then(|v| v.as_u64()).unwrap_or(1);
                        match (path, page) {
                            ("/115", 1) => Json(json!({
                                "code": 200,
                                "message": "success",
                                "data": {
                                    "total": 2,
                                    "content": [
                                        {
                                            "name": "Movies",
                                            "size": 0,
                                            "is_dir": true,
                                            "modified": "2026-01-01T00:00:00Z"
                                        },
                                        {
                                            "name": "readme.txt",
                                            "size": 12,
                                            "is_dir": false,
                                            "modified": "2026-01-02T00:00:00Z"
                                        }
                                    ]
                                }
                            })),
                            ("/115/Movies", 1) => {
                                movies_calls.fetch_add(1, Ordering::SeqCst);
                                Json(json!({
                                    "code": 200,
                                    "message": "success",
                                    "data": {
                                        "total": 1,
                                        "content": [
                                            {
                                                "name": "Dune.mkv",
                                                "size": 4096,
                                                "is_dir": false,
                                                "modified": "2026-01-01T00:00:00Z"
                                            }
                                        ]
                                    }
                                }))
                            }
                            _ => Json(json!({
                                "code": 500,
                                "message": "object not found",
                                "data": null
                            })),
                        }
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let host = format!("http://{}", addr);
        let drive = sample_openlist_drive(&host, "/115");
        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );

        let test_res = provider.test_connection(&drive).await.unwrap();
        assert!(test_res.ok);
        assert_eq!(test_res.version, "v3.40.0");
        assert_eq!(test_res.sample_entries, 2);

        let first = provider
            .pull_tree(TreePullRequest {
                drive: &drive,
                control: None,
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: None,
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.nodes.len(), 3);
        assert_eq!(movies_list_calls.load(Ordering::SeqCst), 1);

        let cached = OpenListCachedTree::from_nodes(first.nodes.clone());
        let second = provider
            .pull_tree(TreePullRequest {
                drive: &drive,
                control: None,
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: Some(cached),
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.nodes.len(), 3);
        assert_eq!(
            movies_list_calls.load(Ordering::SeqCst),
            1,
            "unchanged Movies directory should be pruned on second pull"
        );

        srv.abort();
    }

    #[test]
    fn test_openlist_defaults_path_normalization_and_retry_after_clamping() {
        let defaults = OpenListSourceConfig::default();
        assert!(!defaults.prune_unchanged_dirs);

        assert_eq!(
            normalize_openlist_remote_path("/Media/../Secret/./a.mkv"),
            "/Secret/a.mkv"
        );
        assert_eq!(
            normalize_openlist_remote_path("/../../etc/passwd"),
            "/etc/passwd"
        );
        assert_eq!(normalize_openlist_remote_path("/.."), "/");

        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static("18446744073709551615"),
        );
        assert_eq!(
            parse_retry_after_header(&headers),
            Some(Duration::from_secs(
                crate::cloud_source::throttle::MAX_BACKOFF_SECS
            ))
        );
    }

    #[tokio::test]
    async fn test_download_file_to_path_same_origin_auth_and_nested_same_name_root() {
        let seen_get_path = Arc::new(parking_lot::Mutex::new(String::new()));
        let seen_get_path_srv = Arc::clone(&seen_get_path);
        let third_party_auth = Arc::new(parking_lot::Mutex::new(Option::<String>::None));
        let third_party_auth_srv = Arc::clone(&third_party_auth);
        let same_origin_auth = Arc::new(parking_lot::Mutex::new(Option::<String>::None));
        let same_origin_auth_srv = Arc::clone(&same_origin_auth);

        let third_party_app = Router::new().route(
            "/external/movie.nfo",
            get(move |headers: axum::http::HeaderMap| {
                let auth_slot = Arc::clone(&third_party_auth_srv);
                async move {
                    *auth_slot.lock() = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    "external-nfo"
                }
            }),
        );
        let tp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tp_addr = tp_listener.local_addr().unwrap();
        let tp_srv = tokio::spawn(async move {
            let _ = axum::serve(tp_listener, third_party_app).await;
        });
        let tp_url = format!("http://{}/external/movie.nfo", tp_addr);
        let tp_url_for_get = tp_url.clone();

        let ol_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ol_addr = ol_listener.local_addr().unwrap();
        let same_url = format!("http://{}/d/local.nfo", ol_addr);
        let same_url_for_get = same_url.clone();

        let ol_app = Router::new()
            .route(
                "/api/fs/get",
                post(move |Json(body): Json<serde_json::Value>| {
                    let path_slot = Arc::clone(&seen_get_path_srv);
                    let ext_url = tp_url_for_get.clone();
                    let loc_url = same_url_for_get.clone();
                    async move {
                        let p = body
                            .get("path")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        *path_slot.lock() = p.clone();
                        let raw_url = if p.ends_with("local.nfo") {
                            loc_url
                        } else {
                            ext_url
                        };
                        Json(json!({
                            "code": 200,
                            "message": "success",
                            "data": { "raw_url": raw_url }
                        }))
                    }
                }),
            )
            .route(
                "/d/local.nfo",
                get(move |headers: axum::http::HeaderMap| {
                    let auth_slot = Arc::clone(&same_origin_auth_srv);
                    async move {
                        *auth_slot.lock() = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string);
                        "same-origin-nfo"
                    }
                }),
            );
        let ol_srv = tokio::spawn(async move {
            let _ = axum::serve(ol_listener, ol_app).await;
        });

        let host = format!("http://{}", ol_addr);
        let drive = sample_openlist_drive(&host, "/Media");
        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );
        let tmp = tempfile::TempDir::new().unwrap();

        let ext_dst = tmp.path().join("ext.nfo");
        provider
            .download_file_to_path(&drive, "Media/movie.nfo", &ext_dst, None)
            .await
            .unwrap();
        assert_eq!(seen_get_path.lock().as_str(), "/Media/Media/movie.nfo");
        assert_eq!(
            *third_party_auth.lock(),
            None,
            "Authorization header must not be sent to different-origin raw_url"
        );

        let loc_dst = tmp.path().join("loc.nfo");
        provider
            .download_file_to_path(&drive, "local.nfo", &loc_dst, None)
            .await
            .unwrap();
        assert_eq!(third_party_auth.lock().as_deref(), None);
        assert_eq!(
            same_origin_auth.lock().as_deref(),
            Some("secret-openlist-token"),
            "Authorization header should be sent for same-origin raw_url"
        );

        ol_srv.abort();
        tp_srv.abort();
    }
}
