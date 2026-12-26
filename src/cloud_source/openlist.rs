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
const MAX_PAGES_PER_DIR: usize = 10_000;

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
    if api_path.starts_with('/') {
        format!("{}{}", base, api_path)
    } else {
        format!("{}/{}", base, api_path)
    }
}

fn build_openlist_url(host: &str, api_path: &str) -> Result<String> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        bail!("OpenList 服务地址不能为空");
    }
    if trimmed.chars().any(char::is_control) || api_path.chars().any(char::is_control) {
        bail!("OpenList 服务地址包含非法控制字符");
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| anyhow!("OpenList 服务地址格式无效"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("OpenList 服务地址仅支持 http 或 https 协议");
    }
    if parsed.host_str().is_none_or(|h| h.trim().is_empty()) {
        bail!("OpenList 服务地址缺少有效主机名");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("OpenList 服务地址不允许内嵌认证凭据");
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        bail!("OpenList 服务地址不允许包含查询参数或锚点");
    }
    Ok(join_openlist_url(trimmed, api_path))
}

fn validate_openlist_token(token: &str) -> Result<()> {
    if token.is_empty() {
        return Ok(());
    }
    if token.chars().any(char::is_control) || reqwest::header::HeaderValue::from_str(token).is_err()
    {
        bail!("OpenList 访问令牌包含非法字符");
    }
    Ok(())
}

fn validate_openlist_path_input(path: &str, label: &str) -> Result<()> {
    if path.chars().any(char::is_control) {
        bail!("OpenList {} 包含非法控制字符", label);
    }
    Ok(())
}

fn resolve_download_url(host: &str, raw_url: &str, full_remote: &str) -> Result<String> {
    let trimmed = raw_url.trim();
    if !trimmed.is_empty() {
        if trimmed.chars().any(char::is_control) {
            bail!("OpenList 文件直链包含非法控制字符");
        }
        if trimmed.starts_with("//") {
            bail!("OpenList 文件直链不允许使用协议相对地址");
        }
        if trimmed.starts_with('/') {
            return build_openlist_url(host, trimmed);
        }
        let parsed = url::Url::parse(trimmed).map_err(|_| anyhow!("OpenList 文件直链格式无效"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            bail!("OpenList 文件直链仅支持 http 或 https 协议");
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            bail!("OpenList 文件直链不允许内嵌认证凭据");
        }
        return Ok(trimmed.to_string());
    }
    let encoded = crate::strm::encode_url_path_preserving_slashes(full_remote);
    build_openlist_url(host, &format!("/d{}", encoded))
}

fn redact_secrets_thorough(cfg: &OpenListSourceConfig, raw: &str) -> String {
    let mut secrets: Vec<&str> = Vec::with_capacity(4);
    let tok = cfg.token.trim();
    if !tok.is_empty() {
        secrets.push(tok);
        if tok
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("bearer "))
        {
            let bare = tok[7..].trim();
            if !bare.is_empty() {
                secrets.push(bare);
            }
        }
    }
    let pwd = cfg.password.trim();
    if !pwd.is_empty() {
        secrets.push(cfg.password.as_str());
        if pwd != cfg.password.as_str() {
            secrets.push(pwd);
        }
    }
    secrets.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));

    let mut out = raw.to_string();
    for secret in secrets {
        out = out.replace(secret, "***");
    }
    out
}

fn redact_and_truncate(cfg: &OpenListSourceConfig, raw: &str, max_chars: usize) -> String {
    // Redact before truncating so secrets straddling the truncation boundary cannot leak a prefix.
    let redacted = redact_secrets_thorough(cfg, raw);
    truncate_body_for_log(&redacted, max_chars)
}

fn classify_http_status_error(context: &str, status: reqwest::StatusCode) -> anyhow::Error {
    let code = status.as_u16();
    match code {
        401 | 403 => anyhow!(
            "OpenList 认证失败 (HTTP {})，请检查访问令牌 Token 或目录密码",
            code
        ),
        404 => anyhow!("{}：目标路径或接口不存在 (HTTP 404)", context),
        429 => anyhow!("{}：触发上游限流 (HTTP 429)", context),
        500..=599 => anyhow!("{}：上游服务异常 (HTTP {})", context, code),
        _ => anyhow!("{} (HTTP {})", context, code),
    }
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
        validate_openlist_token(&cfg.token)?;
        validate_openlist_path_input(&raw_cfg.root_path, "根路径")?;

        let settings_url = build_openlist_url(&cfg.host, "/api/public/settings")
            .map_err(|e| anyhow!("OpenList 服务地址校验失败: {}", e))?;
        self.dispatcher
            .validate_openlist_url(&settings_url)
            .map_err(|e| {
                anyhow!(
                    "OpenList 服务地址校验失败: {}",
                    redact_secrets_thorough(&cfg, &e.to_string())
                )
            })?;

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
            let snippet = redact_and_truncate(&cfg, &String::from_utf8_lossy(&settings_bytes), 200);
            tracing::warn!(
                status = settings_status.as_u16(),
                body_snippet = %snippet,
                "OpenList /api/public/settings returned non-success status"
            );
            return Err(classify_http_status_error(
                "OpenList 服务探测失败",
                settings_status,
            ));
        }

        let settings_env: OpenListEnvelope<serde_json::Value> =
            serde_json::from_slice(&settings_bytes)
                .map_err(|e| anyhow!("OpenList settings 响应解析失败: {}", e))?;
        if settings_env.code != 200 {
            let safe_msg = redact_and_truncate(
                &cfg,
                if settings_env.message.trim().is_empty() {
                    "unknown error"
                } else {
                    &settings_env.message
                },
                128,
            );
            bail!(
                "OpenList /api/public/settings 返回错误 (code {}): {}",
                settings_env.code,
                safe_msg
            );
        }
        let version = settings_env
            .data
            .as_ref()
            .and_then(|d| d.get("version"))
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();

        let list_url = build_openlist_url(&cfg.host, "/api/fs/list")
            .map_err(|e| anyhow!("OpenList 接口地址校验失败: {}", e))?;
        self.dispatcher
            .validate_openlist_url(&list_url)
            .map_err(|e| {
                anyhow!(
                    "OpenList 接口地址校验失败: {}",
                    redact_secrets_thorough(&cfg, &e.to_string())
                )
            })?;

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
        if !list_status.is_success() {
            return Err(classify_http_status_error(
                "OpenList 目录列表测试失败",
                list_status,
            ));
        }
        let env: OpenListEnvelope<OpenListListData> = serde_json::from_slice(&list_bytes)
            .map_err(|e| anyhow!("OpenList /api/fs/list 响应解析失败: {}", e))?;
        if env.code != 200 {
            let safe_msg = redact_and_truncate(&cfg, &env.message, 128);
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
            let Some(body_bytes) =
                read_bounded_bytes_cancellable(resp, MAX_JSON_BYTES, control).await?
            else {
                return Ok(None);
            };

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
                return Err(classify_http_status_error(
                    &format!("OpenList /api/fs/list 在路径 '{}' 请求失败", remote_path),
                    status,
                ));
            }

            let env: OpenListEnvelope<OpenListListData> = serde_json::from_slice(&body_bytes)
                .map_err(|e| anyhow!("OpenList /api/fs/list 响应解析失败: {}", e))?;
            if env.code != 200 {
                let safe_msg = redact_and_truncate(cfg, &env.message, 128);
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
            validate_openlist_token(&cfg.token)?;
            validate_openlist_path_input(&cfg.root_path, "根路径")?;

            let list_url = build_openlist_url(&cfg.host, "/api/fs/list")
                .map_err(|e| anyhow!("OpenList 服务地址校验失败: {}", e))?;
            self.dispatcher
                .validate_openlist_url(&list_url)
                .map_err(|e| {
                    anyhow!(
                        "OpenList 服务地址校验失败: {}",
                        redact_secrets_thorough(&cfg, &e.to_string())
                    )
                })?;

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
                    pages_fetched = pages_fetched.saturating_add(1);

                    let entries = list_data.content.unwrap_or_default();
                    let batch_len = entries.len();
                    fetched_in_dir = fetched_in_dir.saturating_add(batch_len);
                    let mut valid_entries_in_page = 0usize;
                    let mut new_nodes_in_page = 0usize;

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
                        valid_entries_in_page = valid_entries_in_page.saturating_add(1);
                        let child_remote_path = join_remote_child_path(&dir_path, name);
                        let node_id = openlist_node_id(&req.drive.drive_id, &child_remote_path);
                        if !seen_ids.insert(node_id.clone()) {
                            continue;
                        }
                        new_nodes_in_page = new_nodes_in_page.saturating_add(1);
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

                        if entry.is_dir && depth.saturating_add(1) < cfg.max_depth {
                            if allow_prune && cached_tree.can_prune_dir(&node_id, modified_time) {
                                pruned_dirs = pruned_dirs.saturating_add(1);
                                cached_tree.collect_descendants(
                                    &node_id,
                                    &mut nodes,
                                    &mut seen_ids,
                                );
                            } else {
                                queue.push_back((
                                    child_remote_path,
                                    node_id,
                                    depth.saturating_add(1),
                                ));
                            }
                        }
                    }

                    if let Some(ref cb) = req.on_progress {
                        cb(pages_fetched, nodes.len(), 1, false);
                    }

                    let repeated_page = valid_entries_in_page > 0 && new_nodes_in_page == 0;
                    if repeated_page {
                        tracing::warn!(
                            drive_id = %req.drive.drive_id,
                            dir = %dir_path,
                            page,
                            "Stopping OpenList pagination after page returned only duplicate entries"
                        );
                    }
                    let natural_end = batch_len == 0
                        || batch_len < cfg.per_page
                        || (list_data.total > 0 && fetched_in_dir >= list_data.total)
                        || repeated_page;
                    if natural_end {
                        break;
                    }
                    if page >= MAX_PAGES_PER_DIR {
                        tracing::warn!(
                            drive_id = %req.drive.drive_id,
                            dir = %dir_path,
                            max_pages = MAX_PAGES_PER_DIR,
                            "Stopping OpenList pagination at MAX_PAGES_PER_DIR safety cap"
                        );
                        break;
                    }
                    let Some(next_page) = page.checked_add(1) else {
                        break;
                    };
                    page = next_page;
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
            validate_openlist_token(&cfg.token)?;
            validate_openlist_path_input(&cfg.root_path, "根路径")?;
            validate_openlist_path_input(remote_path, "远程文件路径")?;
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

            let get_url = build_openlist_url(&cfg.host, "/api/fs/get")
                .map_err(|e| anyhow!("OpenList 下载地址校验失败: {}", e))?;
            self.dispatcher
                .validate_openlist_url(&get_url)
                .map_err(|e| {
                    anyhow!(
                        "OpenList 下载地址校验失败: {}",
                        redact_secrets_thorough(&cfg, &e.to_string())
                    )
                })?;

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
            let resp = if let Some(ctrl) = ctrl_ref {
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => bail!("任务已取消"),
                    res = req.send() => res.map_err(|e| anyhow!("OpenList 获取下载链接失败: {}", e.without_url()))?,
                }
            } else {
                req.send()
                    .await
                    .map_err(|e| anyhow!("OpenList 获取下载链接失败: {}", e.without_url()))?
            };
            let status = resp.status();
            let Some(bytes) =
                read_bounded_bytes_cancellable(resp, MAX_JSON_BYTES, ctrl_ref).await?
            else {
                bail!("任务已取消");
            };
            if !status.is_success() {
                return Err(classify_http_status_error(
                    "OpenList /api/fs/get 请求失败",
                    status,
                ));
            }
            let env: OpenListEnvelope<OpenListGetData> = serde_json::from_slice(&bytes)
                .map_err(|e| anyhow!("OpenList /api/fs/get 响应解析失败: {}", e))?;
            if env.code != 200 {
                let safe_msg = redact_and_truncate(&cfg, &env.message, 128);
                if is_openlist_auth_error(env.code, &env.message) {
                    bail!("OpenList 认证失败 (code {}): {}", env.code, safe_msg);
                }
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
            let download_url = resolve_download_url(&cfg.host, &raw_url, &full_remote)?;

            self.dispatcher
                .validate_openlist_url(&download_url)
                .map_err(|e| {
                    anyhow!(
                        "OpenList 文件直链校验失败: {}",
                        redact_secrets_thorough(&cfg, &e.to_string())
                    )
                })?;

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
            let dl_resp = if let Some(ctrl) = ctrl_ref {
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => bail!("任务已取消"),
                    res = dl_req.send() => res.map_err(|e| anyhow!("OpenList 下载文件失败: {}", e.without_url()))?,
                }
            } else {
                dl_req
                    .send()
                    .await
                    .map_err(|e| anyhow!("OpenList 下载文件失败: {}", e.without_url()))?
            };
            if !dl_resp.status().is_success() {
                return Err(classify_http_status_error(
                    "OpenList 下载文件失败",
                    dl_resp.status(),
                ));
            }
            if dl_resp
                .content_length()
                .is_some_and(|len| len > MAX_META_DOWNLOAD_BYTES)
            {
                bail!("OpenList 元数据文件超过最大允许体积 (64 MiB)");
            }

            if let Some(parent) = dst.parent() {
                crate::path_utils::create_dir_all_inheriting_perms_async(parent).await?;
            }
            let mut file = tokio::fs::File::create(dst).await?;
            let mut stream = dl_resp.bytes_stream();
            let mut written: u64 = 0;

            let write_res: Result<u64> = async {
                loop {
                    let next_chunk = if let Some(ctrl) = ctrl_ref {
                        if ctrl.is_cancelled() {
                            bail!("任务已取消");
                        }
                        tokio::select! {
                            biased;
                            _ = ctrl.cancelled() => bail!("任务已取消"),
                            chunk = stream.next() => chunk,
                        }
                    } else {
                        stream.next().await
                    };
                    let Some(chunk_res) = next_chunk else {
                        break;
                    };
                    let chunk = chunk_res
                        .map_err(|e| anyhow!("OpenList 流式读取失败: {}", e.without_url()))?;
                    written = written.saturating_add(chunk.len() as u64);
                    if written > MAX_META_DOWNLOAD_BYTES {
                        bail!("OpenList 元数据文件超过最大允许体积 (64 MiB)");
                    }
                    file.write_all(&chunk).await?;
                }
                file.flush().await?;
                Ok(written)
            }
            .await;

            match write_res {
                Ok(total) => Ok(total),
                Err(err) => {
                    drop(file);
                    let _ = tokio::fs::remove_file(dst).await;
                    Err(err)
                }
            }
        })
    }
}

async fn read_bounded_bytes(resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>> {
    read_bounded_bytes_cancellable(resp, max_bytes, None)
        .await?
        .ok_or_else(|| anyhow!("任务已取消"))
}

async fn read_bounded_bytes_cancellable(
    resp: reqwest::Response,
    max_bytes: usize,
    control: Option<&JobControl>,
) -> Result<Option<Vec<u8>>> {
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        bail!("响应体超过最大允许大小 ({} bytes)", max_bytes);
    }
    let initial_cap = resp
        .content_length()
        .map(|len| (len as usize).min(max_bytes).min(64 * 1024))
        .unwrap_or(0);
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::with_capacity(initial_cap);
    loop {
        let next_chunk = if let Some(ctrl) = control {
            if ctrl.is_cancelled() {
                return Ok(None);
            }
            tokio::select! {
                biased;
                _ = ctrl.cancelled() => return Ok(None),
                chunk = stream.next() => chunk,
            }
        } else {
            stream.next().await
        };
        let Some(chunk) = next_chunk else {
            break;
        };
        let chunk = chunk.map_err(|e| anyhow!("读取响应体失败: {}", e.without_url()))?;
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            bail!("响应体超过最大允许大小 ({} bytes)", max_bytes);
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(Some(buf))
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

    async fn spawn_mock_server(app: Router) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{}", addr), handle)
    }

    fn sample_cloud_node(
        id: &str,
        parent_id: &str,
        name: &str,
        is_dir: bool,
        modified: i64,
    ) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "ol-test-drive".to_string(),
            parent_id: parent_id.to_string(),
            name: name.to_string(),
            mime_type: if is_dir {
                FOLDER_MIME.to_string()
            } else {
                "video/x-matroska".to_string()
            },
            is_dir,
            size: if is_dir { 0 } else { 1024 },
            md5_checksum: String::new(),
            modified_time: modified,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn test_openlist_url_path_time_header_and_error_helpers() {
        assert_eq!(
            join_openlist_url("  http://localhost:5244/// ", "/api/fs/list"),
            "http://localhost:5244/api/fs/list"
        );
        assert_eq!(
            join_openlist_url("http://localhost:5244", "api/fs/get"),
            "http://localhost:5244/api/fs/get"
        );

        assert_eq!(join_remote_child_path("/", "Movies"), "/Movies");
        assert_eq!(join_remote_child_path("///", " /Movies/ "), "/Movies");
        assert_eq!(
            join_remote_child_path("/Media/", "Dune.mkv"),
            "/Media/Dune.mkv"
        );
        assert_eq!(join_remote_child_path("Media", "Sub"), "/Media/Sub");

        assert_eq!(
            parse_rfc3339_epoch(Some("2026-01-01T00:00:00Z")),
            1_767_225_600
        );
        assert_eq!(
            parse_rfc3339_epoch(Some(" 2026-01-01T08:00:00+08:00 ")),
            1_767_225_600
        );
        assert_eq!(parse_rfc3339_epoch(None), 0);
        assert_eq!(parse_rfc3339_epoch(Some("")), 0);
        assert_eq!(parse_rfc3339_epoch(Some("not-a-timestamp")), 0);

        let mut headers = reqwest::header::HeaderMap::new();
        assert_eq!(parse_retry_after_header(&headers), None);
        headers.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static("Wed, 21 Oct 2026 07:28:00 GMT"),
        );
        assert_eq!(parse_retry_after_header(&headers), None);
        headers.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static(" 7 "),
        );
        assert_eq!(
            parse_retry_after_header(&headers),
            Some(Duration::from_secs(7))
        );

        assert!(is_openlist_rate_limit(429, ""));
        assert!(is_openlist_rate_limit(500, "Too Many Requests"));
        assert!(is_openlist_rate_limit(500, "Rate Limit exceeded"));
        assert!(is_openlist_rate_limit(500, "ratelimit hit"));
        assert!(is_openlist_rate_limit(500, "QPS quota reached"));
        assert!(is_openlist_rate_limit(500, "请求过于频繁"));
        assert!(is_openlist_rate_limit(500, "上游触发限流"));
        assert!(!is_openlist_rate_limit(500, "object not found"));

        assert!(is_openlist_auth_error(401, ""));
        assert!(is_openlist_auth_error(403, ""));
        assert!(is_openlist_auth_error(500, "Unauthorized access"));
        assert!(is_openlist_auth_error(500, "token is expired"));
        assert!(is_openlist_auth_error(500, "Invalid Token"));
        assert!(is_openlist_auth_error(500, "Forbidden directory"));
        assert!(!is_openlist_auth_error(500, "internal server error"));

        let entry_md5 = OpenListFsEntry {
            name: "a.mkv".to_string(),
            size: 10,
            is_dir: false,
            modified: None,
            hash_info: Some(json!({"md5": "  abc123  ", "sha1": "def456"})),
        };
        assert_eq!(entry_md5.md5_checksum(), "abc123");

        let entry_sha1 = OpenListFsEntry {
            name: "b.mkv".to_string(),
            size: 10,
            is_dir: false,
            modified: None,
            hash_info: Some(json!({"sha1": "  deadbeef  "})),
        };
        assert_eq!(entry_sha1.md5_checksum(), "deadbeef");

        let entry_none = OpenListFsEntry {
            name: "c.mkv".to_string(),
            size: 10,
            is_dir: false,
            modified: None,
            hash_info: Some(json!({"md5": 12345})),
        };
        assert_eq!(entry_none.md5_checksum(), "");
    }

    #[test]
    fn test_openlist_cached_tree_pruning_and_descendant_collection() {
        let mut trashed_file = sample_cloud_node("trashed-1", "dir-a", "old.mkv", false, 100);
        trashed_file.trashed = true;

        let nodes = vec![
            sample_cloud_node("dir-a", "ol-test-drive", "A", true, 500),
            sample_cloud_node("dir-empty", "ol-test-drive", "Empty", true, 500),
            sample_cloud_node("dir-b", "dir-a", "B", true, 600),
            sample_cloud_node("file-1", "dir-b", "movie.mkv", false, 600),
            trashed_file,
        ];
        let tree = OpenListCachedTree::from_nodes(nodes);

        assert!(!tree.can_prune_dir("dir-a", 0));
        assert!(!tree.can_prune_dir("dir-a", -1));
        assert!(!tree.can_prune_dir("dir-a", 501));
        assert!(!tree.can_prune_dir("missing", 500));
        assert!(!tree.can_prune_dir("file-1", 600));
        assert!(!tree.can_prune_dir("dir-empty", 500));
        assert!(tree.can_prune_dir("dir-a", 500));

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        seen.insert("dir-a".to_string());
        tree.collect_descendants("dir-a", &mut out, &mut seen);
        let collected_ids: Vec<&str> = out.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(collected_ids, vec!["dir-b", "file-1"]);

        // Cyclic parent references must terminate cleanly without duplicating nodes.
        let cyclic = OpenListCachedTree::from_nodes(vec![
            sample_cloud_node("cyc-1", "cyc-2", "C1", true, 100),
            sample_cloud_node("cyc-2", "cyc-1", "C2", true, 100),
        ]);
        let mut cyc_out = Vec::new();
        let mut cyc_seen = HashSet::new();
        cyc_seen.insert("cyc-1".to_string());
        cyclic.collect_descendants("cyc-1", &mut cyc_out, &mut cyc_seen);
        assert_eq!(cyc_out.len(), 1);
        assert_eq!(cyc_out[0].id, "cyc-2");
    }

    #[test]
    fn test_openlist_provider_type_and_capabilities() {
        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );
        assert_eq!(provider.provider_type(), CloudProviderType::OpenList);
        let caps = provider.capabilities();
        assert!(!caps.supports_incremental_cursor);
        assert!(!caps.supports_push_watch);
        assert!(!caps.supports_cloud_dedupe);
        assert!(caps.supports_direct_meta_download);
    }

    #[tokio::test]
    async fn test_openlist_test_connection_error_and_fallback_paths() {
        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );

        let empty_err = provider
            .test_connection_config(&OpenListSourceConfig::default())
            .await
            .unwrap_err();
        assert!(empty_err.to_string().contains("服务地址"));

        let mut bad_json_drive = sample_openlist_drive("http://127.0.0.1:1", "/");
        bad_json_drive.provider_config_json = "{not-valid-json".to_string();
        assert!(provider.test_connection(&bad_json_drive).await.is_err());

        // Settings returns HTTP 502.
        let (host_502, srv_502) = spawn_mock_server(Router::new().route(
            "/api/public/settings",
            get(|| async { (axum::http::StatusCode::BAD_GATEWAY, "bad gateway") }),
        ))
        .await;
        let cfg_502 = OpenListSourceConfig {
            host: host_502,
            ..Default::default()
        };
        let err = provider.test_connection_config(&cfg_502).await.unwrap_err();
        assert!(err.to_string().contains("HTTP 502"));
        srv_502.abort();

        // Settings returns non-200 code echoing secret token; error must redact it.
        let (host_code, srv_code) = spawn_mock_server(Router::new().route(
            "/api/public/settings",
            get(|| async {
                Json(json!({
                    "code": 500,
                    "message": "leak secret-openlist-token here"
                }))
            }),
        ))
        .await;
        let cfg_code = OpenListSourceConfig {
            host: host_code,
            token: "secret-openlist-token".to_string(),
            ..Default::default()
        };
        let err = provider
            .test_connection_config(&cfg_code)
            .await
            .unwrap_err();
        let err_msg = err.to_string();
        assert!(err_msg.contains("code 500"));
        assert!(!err_msg.contains("secret-openlist-token"));
        srv_code.abort();

        // Settings omits version (falls back to "unknown"); list returns HTTP 401.
        let (host_401, srv_401) = spawn_mock_server(
            Router::new()
                .route(
                    "/api/public/settings",
                    get(|| async { Json(json!({ "code": 200, "data": {} })) }),
                )
                .route(
                    "/api/fs/list",
                    post(|| async { (axum::http::StatusCode::UNAUTHORIZED, "denied") }),
                ),
        )
        .await;
        let cfg_401 = OpenListSourceConfig {
            host: host_401,
            ..Default::default()
        };
        let err = provider.test_connection_config(&cfg_401).await.unwrap_err();
        assert!(err.to_string().contains("HTTP 401"));
        srv_401.abort();

        // List returns envelope auth error and non-auth error, plus fallback sample_entries when total == 0.
        let mode = Arc::new(AtomicUsize::new(0));
        let mode_srv = Arc::clone(&mode);
        let (host_list, srv_list) = spawn_mock_server(
            Router::new()
                .route(
                    "/api/public/settings",
                    get(|| async { Json(json!({ "code": 200, "data": {} })) }),
                )
                .route(
                    "/api/fs/list",
                    post(move || {
                        let m = mode_srv.load(Ordering::SeqCst);
                        async move {
                            match m {
                                0 => Json(json!({
                                    "code": 500,
                                    "message": "token is expired: secret-openlist-token"
                                })),
                                1 => Json(json!({
                                    "code": 500,
                                    "message": "storage error for secret-dir-password"
                                })),
                                _ => Json(json!({
                                    "code": 200,
                                    "message": "success",
                                    "data": {
                                        "total": 0,
                                        "content": [
                                            {"name": "a.mkv", "size": 1, "is_dir": false},
                                            {"name": "b.mkv", "size": 2, "is_dir": false}
                                        ]
                                    }
                                })),
                            }
                        }
                    }),
                ),
        )
        .await;
        let cfg_list = OpenListSourceConfig {
            host: host_list,
            token: "secret-openlist-token".to_string(),
            password: "secret-dir-password".to_string(),
            ..Default::default()
        };

        mode.store(0, Ordering::SeqCst);
        let err = provider
            .test_connection_config(&cfg_list)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("认证失败"));
        assert!(!err.to_string().contains("secret-openlist-token"));

        mode.store(1, Ordering::SeqCst);
        let err = provider
            .test_connection_config(&cfg_list)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("访问失败"));
        assert!(!err.to_string().contains("secret-dir-password"));

        mode.store(2, Ordering::SeqCst);
        let res = provider.test_connection_config(&cfg_list).await.unwrap();
        assert_eq!(res.version, "unknown");
        assert_eq!(res.sample_entries, 2);
        srv_list.abort();
    }

    #[tokio::test]
    async fn test_openlist_pull_tree_pagination_filtering_depth_and_callbacks() {
        let app = Router::new().route(
            "/api/fs/list",
            post(|Json(body): Json<serde_json::Value>| async move {
                let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("/");
                let page = body.get("page").and_then(|v| v.as_u64()).unwrap_or(1);
                match (path, page) {
                    ("/root", 1) => Json(json!({
                        "code": 200,
                        "message": "success",
                        "data": {
                            "total": 4,
                            "content": [
                                {"name": "Level1", "size": 999, "is_dir": true, "modified": "2026-01-01T00:00:00Z", "hash_info": {"md5": "ignored"}},
                                {"name": "movie.mkv", "size": -42, "is_dir": false, "modified": "2026-01-02T00:00:00Z", "hash_info": {"md5": "abc123"}}
                            ]
                        }
                    })),
                    ("/root", 2) => Json(json!({
                        "code": 200,
                        "message": "success",
                        "data": {
                            "total": 4,
                            "content": [
                                {"name": "movie.mkv", "size": 100, "is_dir": false},
                                {"name": "../escape", "size": 10, "is_dir": false},
                                {"name": "bad\\slash", "size": 10, "is_dir": false},
                                {"name": "ctrl\nchar", "size": 10, "is_dir": false},
                                {"name": "..", "size": 10, "is_dir": false},
                                {"name": ".", "size": 10, "is_dir": false},
                                {"name": "   ", "size": 10, "is_dir": false},
                                {"name": "extra.nfo", "size": 55, "is_dir": false, "hash_info": {"sha1": "sha1hash"}}
                            ]
                        }
                    })),
                    ("/root/Level1", 1) => Json(json!({
                        "code": 200,
                        "message": "success",
                        "data": {
                            "total": 1,
                            "content": [
                                {"name": "Level2", "size": 0, "is_dir": true, "modified": "2026-01-01T00:00:00Z"}
                            ]
                        }
                    })),
                    _ => Json(json!({
                        "code": 500,
                        "message": "unexpected traversal beyond max_depth",
                        "data": null
                    })),
                }
            }),
        );

        let (host, srv) = spawn_mock_server(app).await;
        let mut cfg: OpenListSourceConfig =
            serde_json::from_str(&sample_openlist_drive(&host, "/root").provider_config_json)
                .unwrap();
        cfg.max_depth = 2;
        cfg.per_page = 2;
        let mut drive = sample_openlist_drive(&host, "/root");
        drive.provider_config_json = serde_json::to_string(&cfg).unwrap();

        let progress_calls = Arc::new(AtomicUsize::new(0));
        let progress_cb_calls = Arc::clone(&progress_calls);

        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );
        let result = provider
            .pull_tree(TreePullRequest {
                drive: &drive,
                control: None,
                on_progress: Some(Arc::new(move |_pages, _nodes, _workers, _cal| {
                    progress_cb_calls.fetch_add(1, Ordering::SeqCst);
                })),
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: None,
            })
            .await
            .unwrap()
            .unwrap();

        // Expected nodes: Level1, movie.mkv (deduped), extra.nfo, Level2 (not traversed further due to max_depth=2).
        assert_eq!(result.nodes.len(), 4);
        assert_eq!(progress_calls.load(Ordering::SeqCst), 3);

        let level1 = result.nodes.iter().find(|n| n.name == "Level1").unwrap();
        assert!(level1.is_dir);
        assert_eq!(level1.size, 0);
        assert_eq!(level1.md5_checksum, "");
        assert_eq!(level1.mime_type, FOLDER_MIME);

        let movie = result.nodes.iter().find(|n| n.name == "movie.mkv").unwrap();
        assert_eq!(movie.size, 0, "negative size must clamp to 0");
        assert_eq!(movie.md5_checksum, "abc123");

        let extra = result.nodes.iter().find(|n| n.name == "extra.nfo").unwrap();
        assert_eq!(extra.size, 55);
        assert_eq!(extra.md5_checksum, "sha1hash");

        srv.abort();
    }

    #[tokio::test]
    async fn test_openlist_pull_tree_force_refresh_disables_pruning_and_logs_when_pruned() {
        let sub_calls = Arc::new(AtomicUsize::new(0));
        let sub_calls_srv = Arc::clone(&sub_calls);
        let app = Router::new().route(
            "/api/fs/list",
            post(move |Json(body): Json<serde_json::Value>| {
                let calls = Arc::clone(&sub_calls_srv);
                async move {
                    match body.get("path").and_then(|v| v.as_str()).unwrap_or("/") {
                        "/root" => Json(json!({
                            "code": 200,
                            "data": {
                                "total": 1,
                                "content": [
                                    {"name": "Sub", "size": 0, "is_dir": true, "modified": "2026-01-01T00:00:00Z"}
                                ]
                            }
                        })),
                        "/root/Sub" => {
                            calls.fetch_add(1, Ordering::SeqCst);
                            Json(json!({
                                "code": 200,
                                "data": {
                                    "total": 1,
                                    "content": [
                                        {"name": "clip.mkv", "size": 128, "is_dir": false, "modified": "2026-01-01T00:00:00Z"}
                                    ]
                                }
                            }))
                        }
                        _ => Json(json!({ "code": 404, "message": "not found" })),
                    }
                }
            }),
        );

        let (host, srv) = spawn_mock_server(app).await;
        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );
        let drive = sample_openlist_drive(&host, "/root");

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
        assert_eq!(sub_calls.load(Ordering::SeqCst), 1);

        // With prune_unchanged_dirs=true and force_refresh=false, Sub is pruned and on_log is emitted.
        let logs = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let logs_cb = Arc::clone(&logs);
        let _ = provider
            .pull_tree(TreePullRequest {
                drive: &drive,
                control: None,
                on_progress: None,
                on_log: Some(Arc::new(move |msg| logs_cb.lock().push(msg))),
                gdrive_params: None,
                openlist_cached_tree: Some(OpenListCachedTree::from_nodes(first.nodes.clone())),
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sub_calls.load(Ordering::SeqCst), 1);
        assert!(
            logs.lock().iter().any(|m| m.contains("剪枝跳过 1")),
            "expected prune log message"
        );

        // With force_refresh=true, pruning is bypassed even with a matching cache.
        let mut cfg: OpenListSourceConfig =
            serde_json::from_str(&drive.provider_config_json).unwrap();
        cfg.force_refresh = true;
        let mut refresh_drive = drive.clone();
        refresh_drive.provider_config_json = serde_json::to_string(&cfg).unwrap();

        let _ = provider
            .pull_tree(TreePullRequest {
                drive: &refresh_drive,
                control: None,
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: Some(OpenListCachedTree::from_nodes(first.nodes)),
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sub_calls.load(Ordering::SeqCst), 2);
        srv.abort();
    }

    #[tokio::test]
    async fn test_openlist_pull_tree_rate_limit_retries_auth_failfast_and_cancel() {
        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );

        // Empty host is rejected immediately.
        let empty_drive = sample_openlist_drive("", "/");
        assert!(provider
            .pull_tree(TreePullRequest {
                drive: &empty_drive,
                control: None,
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: None,
            })
            .await
            .is_err());

        // HTTP 429 with Retry-After: 0 succeeds on second attempt; envelope rate limit recovers on third.
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_srv = Arc::clone(&attempts);
        let (host_retry, srv_retry) = spawn_mock_server(Router::new().route(
            "/api/fs/list",
            post(move || {
                let n = attempts_srv.fetch_add(1, Ordering::SeqCst);
                async move {
                    let mut headers = axum::http::HeaderMap::new();
                    headers.insert(
                        axum::http::header::RETRY_AFTER,
                        axum::http::HeaderValue::from_static("0"),
                    );
                    match n {
                        0 => (
                            axum::http::StatusCode::TOO_MANY_REQUESTS,
                            headers,
                            Json(json!({"code": 429, "message": "too many requests"})),
                        ),
                        1 => (
                            axum::http::StatusCode::OK,
                            headers,
                            Json(json!({"code": 500, "message": "请求过于频繁"})),
                        ),
                        _ => (
                            axum::http::StatusCode::OK,
                            axum::http::HeaderMap::new(),
                            Json(json!({
                                "code": 200,
                                "data": {
                                    "total": 1,
                                    "content": [{"name": "ok.mkv", "size": 10, "is_dir": false}]
                                }
                            })),
                        ),
                    }
                }
            }),
        ))
        .await;
        let retry_drive = sample_openlist_drive(&host_retry, "/");
        let res = provider
            .pull_tree(TreePullRequest {
                drive: &retry_drive,
                control: None,
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: None,
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(res.nodes.len(), 1);
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
        srv_retry.abort();

        // Exhausting HTTP 429 retries returns error after MAX_RATE_LIMIT_RETRIES + 1 attempts.
        let exhaust_attempts = Arc::new(AtomicUsize::new(0));
        let exhaust_srv = Arc::clone(&exhaust_attempts);
        let (host_exhaust, srv_exhaust) = spawn_mock_server(Router::new().route(
            "/api/fs/list",
            post(move || {
                exhaust_srv.fetch_add(1, Ordering::SeqCst);
                async move {
                    let mut headers = axum::http::HeaderMap::new();
                    headers.insert(
                        axum::http::header::RETRY_AFTER,
                        axum::http::HeaderValue::from_static("0"),
                    );
                    (
                        axum::http::StatusCode::TOO_MANY_REQUESTS,
                        headers,
                        "rate limited",
                    )
                }
            }),
        ))
        .await;
        let exhaust_drive = sample_openlist_drive(&host_exhaust, "/");
        let err = provider
            .pull_tree(TreePullRequest {
                drive: &exhaust_drive,
                control: None,
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: None,
            })
            .await
            .err()
            .expect("exhausted 429 retries must fail");
        assert!(err.to_string().contains("429"));
        assert_eq!(
            exhaust_attempts.load(Ordering::SeqCst),
            MAX_RATE_LIMIT_RETRIES + 1
        );
        srv_exhaust.abort();

        // HTTP 401 fails immediately without retrying.
        let auth_attempts = Arc::new(AtomicUsize::new(0));
        let auth_srv = Arc::clone(&auth_attempts);
        let (host_auth, srv_auth) = spawn_mock_server(Router::new().route(
            "/api/fs/list",
            post(move || {
                auth_srv.fetch_add(1, Ordering::SeqCst);
                async move { (axum::http::StatusCode::UNAUTHORIZED, "unauthorized") }
            }),
        ))
        .await;
        let auth_drive = sample_openlist_drive(&host_auth, "/");
        let err = provider
            .pull_tree(TreePullRequest {
                drive: &auth_drive,
                control: None,
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: None,
            })
            .await
            .err()
            .expect("HTTP 401 must fail immediately");
        assert!(err.to_string().contains("HTTP 401"));
        assert_eq!(auth_attempts.load(Ordering::SeqCst), 1);

        // Pre-cancelled JobControl returns Ok(None) without invoking the server.
        let ctrl = Arc::new(JobControl::new());
        ctrl.cancel();
        let cancelled_res = provider
            .pull_tree(TreePullRequest {
                drive: &auth_drive,
                control: Some(ctrl),
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: None,
            })
            .await
            .unwrap();
        assert!(cancelled_res.is_none());
        assert_eq!(auth_attempts.load(Ordering::SeqCst), 1);
        srv_auth.abort();
    }

    #[tokio::test]
    async fn test_openlist_download_relative_fallback_errors_and_cancellation() {
        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );
        let tmp = tempfile::TempDir::new().unwrap();

        // Empty host and pre-cancelled JobControl fail fast.
        let empty_drive = sample_openlist_drive("", "/");
        assert!(provider
            .download_file_to_path(&empty_drive, "a.nfo", &tmp.path().join("a.nfo"), None)
            .await
            .is_err());

        let pre_cancelled = Arc::new(JobControl::new());
        pre_cancelled.cancel();
        let dummy_drive = sample_openlist_drive("http://127.0.0.1:1", "/");
        let err = provider
            .download_file_to_path(
                &dummy_drive,
                "a.nfo",
                &tmp.path().join("cancelled.nfo"),
                Some(pre_cancelled),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("取消"));

        let seen_rel_auth = Arc::new(parking_lot::Mutex::new(Option::<String>::None));
        let seen_rel_auth_srv = Arc::clone(&seen_rel_auth);
        let cancel_gate = Arc::new(tokio::sync::Notify::new());
        let cancel_gate_srv = Arc::clone(&cancel_gate);
        let cancel_ctrl = Arc::new(JobControl::new());
        let cancel_ctrl_srv = Arc::clone(&cancel_ctrl);

        let app = Router::new()
            .route(
                "/api/fs/get",
                post(|Json(body): Json<serde_json::Value>| async move {
                    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("");
                    match path {
                        "/rel.nfo" => (
                            axum::http::StatusCode::OK,
                            Json(json!({
                                "code": 200,
                                "data": { "raw_url": "/raw/rel.nfo" }
                            })),
                        ),
                        "/fallback/my movie.nfo" => (
                            axum::http::StatusCode::OK,
                            Json(json!({
                                "code": 200,
                                "data": { "raw_url": "" }
                            })),
                        ),
                        "/err-code.nfo" => (
                            axum::http::StatusCode::OK,
                            Json(json!({
                                "code": 500,
                                "message": "failed with secret-openlist-token"
                            })),
                        ),
                        "/err-http.nfo" => (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            Json(json!({"code": 500})),
                        ),
                        "/missing-dl.nfo" => (
                            axum::http::StatusCode::OK,
                            Json(json!({
                                "code": 200,
                                "data": { "raw_url": "/raw/missing.nfo" }
                            })),
                        ),
                        "/stream-cancel.nfo" => (
                            axum::http::StatusCode::OK,
                            Json(json!({
                                "code": 200,
                                "data": { "raw_url": "/raw/stream-cancel.nfo" }
                            })),
                        ),
                        _ => (
                            axum::http::StatusCode::NOT_FOUND,
                            Json(json!({"code": 404, "message": "not found"})),
                        ),
                    }
                }),
            )
            .route(
                "/raw/rel.nfo",
                get(move |headers: axum::http::HeaderMap| {
                    let slot = Arc::clone(&seen_rel_auth_srv);
                    async move {
                        *slot.lock() = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string);
                        "relative-payload"
                    }
                }),
            )
            .route(
                "/d/fallback/my%20movie.nfo",
                get(|| async { "fallback-nfo" }),
            )
            .route(
                "/raw/missing.nfo",
                get(|| async { (axum::http::StatusCode::NOT_FOUND, "missing") }),
            )
            .route(
                "/raw/stream-cancel.nfo",
                get(move || {
                    let gate = Arc::clone(&cancel_gate_srv);
                    let ctrl = Arc::clone(&cancel_ctrl_srv);
                    async move {
                        let stream = async_stream_chunks(gate, ctrl);
                        axum::body::Body::from_stream(stream)
                    }
                }),
            );

        let (host, srv) = spawn_mock_server(app).await;
        let drive = sample_openlist_drive(&host, "/");

        // Relative raw_url resolves against host and sends Authorization header.
        let rel_dst = tmp.path().join("nested/dir/rel.nfo");
        let written = provider
            .download_file_to_path(&drive, "rel.nfo", &rel_dst, None)
            .await
            .unwrap();
        assert_eq!(written, b"relative-payload".len() as u64);
        assert_eq!(
            std::fs::read_to_string(&rel_dst).unwrap(),
            "relative-payload"
        );
        assert_eq!(
            seen_rel_auth.lock().as_deref(),
            Some("secret-openlist-token")
        );

        // Empty raw_url falls back to /d{encoded_full_remote}.
        let fb_dst = tmp.path().join("fb.nfo");
        let fb_written = provider
            .download_file_to_path(&drive, "fallback/my movie.nfo", &fb_dst, None)
            .await
            .unwrap();
        assert_eq!(fb_written, b"fallback-nfo".len() as u64);
        assert_eq!(std::fs::read_to_string(&fb_dst).unwrap(), "fallback-nfo");

        // Envelope error redacts token; HTTP 500 and download 404 propagate errors.
        let code_err = provider
            .download_file_to_path(&drive, "err-code.nfo", &tmp.path().join("e1.nfo"), None)
            .await
            .unwrap_err();
        assert!(code_err.to_string().contains("code 500"));
        assert!(!code_err.to_string().contains("secret-openlist-token"));

        let http_err = provider
            .download_file_to_path(&drive, "err-http.nfo", &tmp.path().join("e2.nfo"), None)
            .await
            .unwrap_err();
        assert!(http_err.to_string().contains("HTTP 500"));

        let dl_err = provider
            .download_file_to_path(&drive, "missing-dl.nfo", &tmp.path().join("e3.nfo"), None)
            .await
            .unwrap_err();
        assert!(dl_err.to_string().contains("HTTP 404"));

        // Mid-stream cancellation removes partial file and returns cancellation error.
        let partial_dst = tmp.path().join("partial.nfo");
        let cancel_err = provider
            .download_file_to_path(
                &drive,
                "stream-cancel.nfo",
                &partial_dst,
                Some(Arc::clone(&cancel_ctrl)),
            )
            .await
            .unwrap_err();
        assert!(cancel_err.to_string().contains("取消"));
        assert!(
            !partial_dst.exists(),
            "partial file must be removed when cancelled mid-stream"
        );

        srv.abort();
    }

    fn async_stream_chunks(
        gate: Arc<tokio::sync::Notify>,
        ctrl: Arc<JobControl>,
    ) -> impl futures::Stream<Item = std::result::Result<axum::body::Bytes, std::io::Error>> {
        futures::stream::unfold((0u8, gate, ctrl), |(step, gate, ctrl)| async move {
            match step {
                0 => Some((
                    Ok(axum::body::Bytes::from_static(b"chunk-1")),
                    (1, gate, ctrl),
                )),
                1 => {
                    ctrl.cancel();
                    gate.notify_one();
                    Some((
                        Ok(axum::body::Bytes::from_static(b"chunk-2")),
                        (2, gate, ctrl),
                    ))
                }
                _ => None,
            }
        })
    }

    #[tokio::test]
    async fn test_read_bounded_bytes_enforces_max_size() {
        let (host, srv) = spawn_mock_server(
            Router::new().route("/payload", get(|| async { "0123456789abcdef" })),
        )
        .await;
        let client = reqwest::Client::new();

        let ok_resp = client
            .get(format!("{}/payload", host))
            .send()
            .await
            .unwrap();
        let bytes = read_bounded_bytes(ok_resp, 16).await.unwrap();
        assert_eq!(bytes, b"0123456789abcdef");

        let err_resp = client
            .get(format!("{}/payload", host))
            .send()
            .await
            .unwrap();
        let err = read_bounded_bytes(err_resp, 8).await.unwrap_err();
        assert!(err.to_string().contains("超过最大允许大小"));

        srv.abort();
    }

    #[tokio::test]
    async fn test_read_bounded_bytes_cancellable_aborts_stalled_stream() {
        let started = Arc::new(tokio::sync::Notify::new());
        let started_srv = Arc::clone(&started);
        let (host, srv) = spawn_mock_server(Router::new().route(
            "/stalled",
            get(move || {
                let started_srv = Arc::clone(&started_srv);
                async move {
                    let stream = futures::stream::unfold(
                        (0u8, started_srv),
                        |(step, started_srv)| async move {
                            match step {
                                0 => {
                                    started_srv.notify_one();
                                    Some((
                                        Ok::<axum::body::Bytes, std::io::Error>(
                                            axum::body::Bytes::from_static(b"partial"),
                                        ),
                                        (1, started_srv),
                                    ))
                                }
                                _ => {
                                    std::future::pending::<()>().await;
                                    None
                                }
                            }
                        },
                    );
                    axum::body::Body::from_stream(stream)
                }
            }),
        ))
        .await;

        let ctrl = Arc::new(JobControl::new());
        let client = reqwest::Client::new();
        let resp = client
            .get(format!("{}/stalled", host))
            .send()
            .await
            .unwrap();
        let ctrl_bg = Arc::clone(&ctrl);
        let handle = tokio::spawn(async move {
            read_bounded_bytes_cancellable(resp, 1024, Some(&ctrl_bg)).await
        });

        started.notified().await;
        ctrl.cancel();

        let res = tokio::time::timeout(Duration::from_millis(600), handle)
            .await
            .expect("cancel must abort stalled body read promptly")
            .expect("task join")
            .expect("cancelled returns Ok(None)");
        assert!(res.is_none());

        srv.abort();
    }

    #[tokio::test]
    async fn test_download_file_to_path_rejects_oversize_content_length_without_creating_file() {
        let (host, srv) = spawn_mock_server(
            Router::new()
                .route(
                    "/api/fs/get",
                    post(|| async {
                        Json(json!({
                            "code": 200,
                            "message": "success",
                            "data": { "raw_url": "/huge.bin" }
                        }))
                    }),
                )
                .route(
                    "/huge.bin",
                    get(|| async {
                        (
                            [(
                                reqwest::header::CONTENT_LENGTH,
                                (MAX_META_DOWNLOAD_BYTES + 1).to_string(),
                            )],
                            axum::body::Body::from_stream(futures::stream::pending::<
                                std::result::Result<axum::body::Bytes, std::io::Error>,
                            >()),
                        )
                    }),
                ),
        )
        .await;

        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );
        let drive = sample_openlist_drive(&host, "/");
        let dir = tempfile::tempdir().unwrap();
        let dst = dir.path().join("huge.bin");

        let err = provider
            .download_file_to_path(&drive, "/huge.bin", &dst, None)
            .await
            .expect_err("oversize Content-Length must fail fast");
        assert!(err.to_string().contains("超过最大允许体积"));
        assert!(!dst.exists(), "destination file must not be created");

        srv.abort();
    }

    #[tokio::test]
    async fn test_download_file_to_path_cleans_up_partial_file_on_stalled_cancel() {
        let started = Arc::new(tokio::sync::Notify::new());
        let started_srv = Arc::clone(&started);
        let (host, srv) = spawn_mock_server(
            Router::new()
                .route(
                    "/api/fs/get",
                    post(|| async {
                        Json(json!({
                            "code": 200,
                            "message": "success",
                            "data": { "raw_url": "/slow.nfo" }
                        }))
                    }),
                )
                .route(
                    "/slow.nfo",
                    get(move || {
                        let started_srv = Arc::clone(&started_srv);
                        async move {
                            let stream = futures::stream::unfold(
                                (0u8, started_srv),
                                |(step, started_srv)| async move {
                                    match step {
                                        0 => {
                                            started_srv.notify_one();
                                            Some((
                                                Ok::<axum::body::Bytes, std::io::Error>(
                                                    axum::body::Bytes::from_static(b"<movie>"),
                                                ),
                                                (1, started_srv),
                                            ))
                                        }
                                        _ => {
                                            std::future::pending::<()>().await;
                                            None
                                        }
                                    }
                                },
                            );
                            axum::body::Body::from_stream(stream)
                        }
                    }),
                ),
        )
        .await;

        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );
        let drive = sample_openlist_drive(&host, "/");
        let dir = tempfile::tempdir().unwrap();
        let dst = dir.path().join("slow.nfo");
        let ctrl = Arc::new(JobControl::new());

        let dst_bg = dst.clone();
        let ctrl_bg = Arc::clone(&ctrl);
        let handle = tokio::spawn(async move {
            provider
                .download_file_to_path(&drive, "/slow.nfo", &dst_bg, Some(ctrl_bg))
                .await
        });

        started.notified().await;
        ctrl.cancel();

        let err = tokio::time::timeout(Duration::from_millis(600), handle)
            .await
            .expect("cancel must abort stalled download promptly")
            .expect("task join")
            .expect_err("cancelled download must return error");
        assert!(err.to_string().contains("取消"));
        assert!(!dst.exists(), "partial file must be removed on cancel");

        srv.abort();
    }

    #[test]
    fn test_build_openlist_url_token_and_download_url_security_boundaries() {
        assert_eq!(
            build_openlist_url("https://example.com/alist/", "/api/fs/list").unwrap(),
            "https://example.com/alist/api/fs/list"
        );
        assert!(build_openlist_url("", "/api/fs/list").is_err());
        assert!(build_openlist_url("ftp://example.com", "/api/fs/list").is_err());
        assert!(build_openlist_url("http://user:secret@example.com", "/api/fs/list").is_err());
        assert!(build_openlist_url("http://example.com?foo=bar", "/api/fs/list").is_err());
        assert!(build_openlist_url("http://example.com#frag", "/api/fs/list").is_err());
        assert!(build_openlist_url("http://example.com\r\nX: y", "/api/fs/list").is_err());

        assert!(validate_openlist_token("").is_ok());
        assert!(validate_openlist_token("Bearer valid-token.123").is_ok());
        let bad_tok_err = validate_openlist_token("tok\r\nInjected: secret-val").unwrap_err();
        assert!(!bad_tok_err.to_string().contains("secret-val"));

        assert_eq!(
            resolve_download_url(
                "https://ol.example.com",
                "https://cdn.example.com/file.nfo?sig=abc&exp=123",
                "/file.nfo"
            )
            .unwrap(),
            "https://cdn.example.com/file.nfo?sig=abc&exp=123"
        );
        assert_eq!(
            resolve_download_url("https://ol.example.com/sub", "/d/a.nfo", "/a.nfo").unwrap(),
            "https://ol.example.com/sub/d/a.nfo"
        );
        assert!(
            resolve_download_url("https://ol.example.com", "//evil.example/a.nfo", "/a.nfo")
                .is_err()
        );
        assert!(
            resolve_download_url("https://ol.example.com", "file:///etc/passwd", "/a.nfo").is_err()
        );
        assert!(resolve_download_url(
            "https://ol.example.com",
            "https://user:pass@cdn.example.com/a.nfo",
            "/a.nfo"
        )
        .is_err());
        assert!(resolve_download_url(
            "https://ol.example.com",
            "https://cdn.example.com/a\rnfo",
            "/a.nfo"
        )
        .is_err());
    }

    #[test]
    fn test_redact_and_truncate_prevents_boundary_prefix_leak_and_strips_bearer() {
        let cfg = OpenListSourceConfig {
            host: "http://127.0.0.1:5244".to_string(),
            token: "Bearer super-secret-jwt-token".to_string(),
            password: "  spaced-dir-pass  ".to_string(),
            ..Default::default()
        };

        // Secret straddling the 40-char truncation boundary must be redacted before truncation.
        let padded = format!("{}super-secret-jwt-token tail", "a".repeat(32));
        let safe = redact_and_truncate(&cfg, &padded, 40);
        assert!(!safe.contains("super-se"));
        assert!(safe.contains("***"));

        let bearer_echo =
            "auth failed for Bearer super-secret-jwt-token and [  spaced-dir-pass  ] / spaced-dir-pass";
        let safe_echo = redact_and_truncate(&cfg, bearer_echo, 128);
        assert!(!safe_echo.contains("super-secret-jwt-token"));
        assert!(!safe_echo.contains("spaced-dir-pass"));
        assert!(safe_echo.contains("[***]"));

        // Whitespace-only passwords must not mask ordinary spaces in log output.
        let ws_cfg = OpenListSourceConfig {
            host: "http://127.0.0.1:5244".to_string(),
            password: "   ".to_string(),
            ..Default::default()
        };
        assert_eq!(
            redact_and_truncate(&ws_cfg, "plain   spaced message", 64),
            "plain   spaced message"
        );

        // When password is a substring of token, longest-first ordering must fully redact the token.
        let overlap_cfg = OpenListSourceConfig {
            host: "http://127.0.0.1:5244".to_string(),
            token: "Bearer alist-1234-secret-token".to_string(),
            password: "1234".to_string(),
            ..Default::default()
        };
        let overlap_msg =
            "header=Bearer alist-1234-secret-token bare=alist-1234-secret-token pwd=1234";
        let safe_overlap = redact_and_truncate(&overlap_cfg, overlap_msg, 128);
        assert_eq!(safe_overlap, "header=*** bare=*** pwd=***");
        assert!(!safe_overlap.contains("alist-"));
        assert!(!safe_overlap.contains("secret-token"));
        assert!(!safe_overlap.contains("1234"));
    }

    #[tokio::test]
    async fn test_openlist_pull_tree_terminates_on_repeated_pages_without_total() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_srv = Arc::clone(&calls);

        let app = Router::new().route(
            "/api/fs/list",
            post(move || {
                calls_srv.fetch_add(1, Ordering::SeqCst);
                async move {
                    // Always return the same 2 entries with total=0 to simulate a broken server ignoring `page`.
                    Json(json!({
                        "code": 200,
                        "message": "success",
                        "data": {
                            "total": 0,
                            "content": [
                                {"name": "a.mkv", "size": 100, "is_dir": false},
                                {"name": "b.mkv", "size": 200, "is_dir": false}
                            ]
                        }
                    }))
                }
            }),
        );

        let (host, srv) = spawn_mock_server(app).await;
        let drive = sample_openlist_drive(&host, "/");
        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );

        let res = provider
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

        assert_eq!(res.nodes.len(), 2);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "pagination must stop immediately on the first repeated page"
        );
        srv.abort();
    }

    #[tokio::test]
    async fn test_openlist_malformed_empty_and_http_error_classification() {
        let settings_mode = Arc::new(AtomicUsize::new(0));
        let settings_mode_srv = Arc::clone(&settings_mode);
        let list_mode = Arc::new(AtomicUsize::new(0));
        let list_mode_srv = Arc::clone(&list_mode);
        let list_calls = Arc::new(AtomicUsize::new(0));
        let list_calls_srv = Arc::clone(&list_calls);
        let get_mode = Arc::new(AtomicUsize::new(0));
        let get_mode_srv = Arc::clone(&get_mode);

        let app = Router::new()
            .route(
                "/api/public/settings",
                get(move || {
                    let m = settings_mode_srv.load(Ordering::SeqCst);
                    async move {
                        match m {
                            0 => (axum::http::StatusCode::OK, "".to_string()),
                            1 => (axum::http::StatusCode::OK, "{not-json".to_string()),
                            2 => (axum::http::StatusCode::OK, "{}".to_string()),
                            _ => (
                                axum::http::StatusCode::OK,
                                json!({"code": 200, "data": {"version": "v3.41.0"}}).to_string(),
                            ),
                        }
                    }
                }),
            )
            .route(
                "/api/fs/list",
                post(move || {
                    list_calls_srv.fetch_add(1, Ordering::SeqCst);
                    let m = list_mode_srv.load(Ordering::SeqCst);
                    async move {
                        match m {
                            0 => (
                                axum::http::StatusCode::TOO_MANY_REQUESTS,
                                "slow down".to_string(),
                            ),
                            1 => (axum::http::StatusCode::NOT_FOUND, "missing".to_string()),
                            2 => (
                                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                                "down".to_string(),
                            ),
                            3 => (axum::http::StatusCode::FORBIDDEN, "forbidden".to_string()),
                            _ => (axum::http::StatusCode::OK, "not-valid-json".to_string()),
                        }
                    }
                }),
            )
            .route(
                "/api/fs/get",
                post(move || {
                    let m = get_mode_srv.load(Ordering::SeqCst);
                    async move {
                        match m {
                            0 => (axum::http::StatusCode::FORBIDDEN, "denied".to_string()),
                            1 => (axum::http::StatusCode::OK, "".to_string()),
                            _ => (
                                axum::http::StatusCode::OK,
                                json!({"code": 200, "data": {"raw_url": "//evil.example/a.nfo"}})
                                    .to_string(),
                            ),
                        }
                    }
                }),
            );

        let (host, srv) = spawn_mock_server(app).await;
        let provider = OpenListProvider::new(
            test_dispatcher_allowing_loopback(),
            Arc::new(RateLimiterRegistry::new()),
        );
        let cfg = OpenListSourceConfig {
            host: host.clone(),
            ..Default::default()
        };

        // Empty body, malformed JSON, and missing `code` on /api/public/settings all fail safely.
        settings_mode.store(0, Ordering::SeqCst);
        assert!(provider.test_connection_config(&cfg).await.is_err());

        settings_mode.store(1, Ordering::SeqCst);
        assert!(provider.test_connection_config(&cfg).await.is_err());

        settings_mode.store(2, Ordering::SeqCst);
        let missing_code_err = provider.test_connection_config(&cfg).await.unwrap_err();
        assert!(missing_code_err.to_string().contains("code 0"));

        // Interactive test_connection_config must fail fast on 429 without retrying, and classify 404/503/403.
        settings_mode.store(3, Ordering::SeqCst);
        list_calls.store(0, Ordering::SeqCst);
        list_mode.store(0, Ordering::SeqCst);
        let err_429 = provider.test_connection_config(&cfg).await.unwrap_err();
        assert!(err_429.to_string().contains("HTTP 429"));
        assert_eq!(list_calls.load(Ordering::SeqCst), 1);

        list_mode.store(1, Ordering::SeqCst);
        let err_404 = provider.test_connection_config(&cfg).await.unwrap_err();
        assert!(err_404.to_string().contains("HTTP 404"));

        list_mode.store(2, Ordering::SeqCst);
        let err_503 = provider.test_connection_config(&cfg).await.unwrap_err();
        assert!(err_503.to_string().contains("HTTP 503"));

        list_mode.store(3, Ordering::SeqCst);
        let err_403 = provider.test_connection_config(&cfg).await.unwrap_err();
        assert!(err_403.to_string().contains("HTTP 403"));

        list_mode.store(4, Ordering::SeqCst);
        let err_bad_json = provider.test_connection_config(&cfg).await.unwrap_err();
        assert!(err_bad_json.to_string().contains("响应解析失败"));

        // pull_tree fails cleanly on HTTP 404 and malformed JSON.
        let drive = sample_openlist_drive(&host, "/");
        list_mode.store(1, Ordering::SeqCst);
        let pull_404 = provider
            .pull_tree(TreePullRequest {
                drive: &drive,
                control: None,
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: None,
            })
            .await
            .err()
            .expect("pull_tree HTTP 404 must fail");
        assert!(pull_404.to_string().contains("HTTP 404"));

        // download_file_to_path rejects control chars, HTTP 403, empty JSON, and protocol-relative raw_url.
        let tmp = tempfile::tempdir().unwrap();
        let ctrl_err = provider
            .download_file_to_path(&drive, "bad\npath.nfo", &tmp.path().join("x.nfo"), None)
            .await
            .unwrap_err();
        assert!(ctrl_err.to_string().contains("控制字符"));

        get_mode.store(0, Ordering::SeqCst);
        let get_403 = provider
            .download_file_to_path(&drive, "a.nfo", &tmp.path().join("a.nfo"), None)
            .await
            .unwrap_err();
        assert!(get_403.to_string().contains("HTTP 403"));

        get_mode.store(1, Ordering::SeqCst);
        assert!(provider
            .download_file_to_path(&drive, "a.nfo", &tmp.path().join("a.nfo"), None)
            .await
            .is_err());

        get_mode.store(2, Ordering::SeqCst);
        let proto_rel_err = provider
            .download_file_to_path(&drive, "a.nfo", &tmp.path().join("a.nfo"), None)
            .await
            .unwrap_err();
        assert!(proto_rel_err.to_string().contains("协议相对地址"));

        srv.abort();
    }
}
