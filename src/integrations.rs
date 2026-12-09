use crate::models::*;
use crate::outbound::{
    build_redirect_policy, truncate_body_for_log, OutboundPolicy, ValidatingDnsResolver,
};
use anyhow::{anyhow, bail, Result};
use futures::stream::{self, StreamExt};
use hmac::{Hmac, Mac};
use parking_lot::{Mutex, RwLock};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyLibraryBrief {
    pub name: String,
    pub item_id: String,
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyTestResult {
    pub server_name: String,
    pub version: String,
    pub operating_system: String,
    pub libraries: Vec<EmbyLibraryBrief>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RcloneRefreshHint {
    pub path: String,
    pub is_dir: bool,
    pub is_deleted: bool,
}

const BULK_CREATE_COLLAPSE_THRESHOLD: usize = 3;

pub fn norm_slash_path(p: &str) -> String {
    let raw = p.trim().replace('\\', "/");
    if raw.is_empty() {
        return String::new();
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn parent_slash_path(p: &str) -> String {
    let norm = norm_slash_path(p);
    if norm.is_empty() || norm == "/" {
        return "/".to_string();
    }
    match norm.rfind('/') {
        Some(0) => "/".to_string(),
        Some(idx) => norm[..idx].to_string(),
        None => String::new(),
    }
}

pub fn is_strict_descendant_path(child: &str, ancestor: &str) -> bool {
    let c = norm_slash_path(child);
    let a = norm_slash_path(ancestor);
    if c.is_empty() || a.is_empty() || c == a {
        return false;
    }
    if a == "/" {
        return c.starts_with('/') && c.len() > 1;
    }
    c.starts_with(&format!("{}/", a))
}

pub fn optimize_downstream_events(
    events: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Vec<DownstreamChangeEvent> {
    let mut protected_set: HashSet<String> = HashSet::new();
    protected_set.insert(String::new());
    protected_set.insert("/".to_string());
    for r in protected_roots {
        let n = norm_slash_path(r);
        if !n.is_empty() {
            protected_set.insert(n);
        }
    }

    // Step 1: exact dedup by (action, norm_local_path)
    let mut deduped: Vec<DownstreamChangeEvent> = Vec::with_capacity(events.len());
    let mut idx_by_key: HashMap<(String, String), usize> = HashMap::new();
    for ev in events {
        let norm_lp = norm_slash_path(&ev.local_path);
        let key = (ev.action.clone(), norm_lp.clone());
        if let Some(&idx) = idx_by_key.get(&key) {
            if ev.is_dir {
                deduped[idx].is_dir = true;
                deduped[idx].media_kind = "folder".to_string();
            }
            if deduped[idx].cloud_rel_path.is_empty() && !ev.cloud_rel_path.is_empty() {
                deduped[idx].cloud_rel_path = ev.cloud_rel_path.clone();
            }
            continue;
        }
        let mut cloned = ev.clone();
        cloned.local_path = norm_lp;
        if !cloned.cloud_rel_path.is_empty() {
            cloned.cloud_rel_path = norm_slash_path(&cloned.cloud_rel_path);
        }
        idx_by_key.insert(key, deduped.len());
        deduped.push(cloned);
    }

    // Step 2: partition deletes first, then creates, then upgrades/others
    let mut deletes = Vec::new();
    let mut creates = Vec::new();
    let mut others = Vec::new();
    for ev in deduped {
        match ev.action.as_str() {
            "delete" => deletes.push(ev),
            "create" => creates.push(ev),
            _ => others.push(ev),
        }
    }

    let prune_ancestors = |list: Vec<DownstreamChangeEvent>| -> Vec<DownstreamChangeEvent> {
        let dir_ancestors: Vec<String> = list
            .iter()
            .filter(|e| e.is_dir && !e.local_path.is_empty())
            .map(|e| e.local_path.clone())
            .collect();
        if dir_ancestors.is_empty() {
            return list;
        }
        list.into_iter()
            .filter(|e| {
                !dir_ancestors
                    .iter()
                    .any(|anc| is_strict_descendant_path(&e.local_path, anc))
            })
            .collect()
    };

    // Step 3: prune child events already covered by an ancestor folder event
    deletes = prune_ancestors(deletes);
    creates = prune_ancestors(creates);

    // Step 4: suppress redundant sibling metadata (.jpg/.nfo) creates when same parent already has strm/folder activity
    let mut active_media_dirs: HashSet<String> = HashSet::new();
    for ev in creates.iter().chain(others.iter()) {
        if ev.media_kind == "folder" || ev.is_dir {
            active_media_dirs.insert(ev.local_path.clone());
        } else if ev.media_kind == "strm" {
            active_media_dirs.insert(parent_slash_path(&ev.local_path));
        }
    }
    if !active_media_dirs.is_empty() {
        creates.retain(|ev| {
            if ev.media_kind != "metadata" || ev.is_dir {
                return true;
            }
            let p = parent_slash_path(&ev.local_path);
            !active_media_dirs.contains(&p)
        });
    }

    // Step 5: collapse >= 3 file creates in the same non-protected parent dir into 1 folder create
    // (NEVER collapse individual file deletes into a parent folder delete!)
    let mut parent_counts: HashMap<String, usize> = HashMap::new();
    for ev in &creates {
        if ev.is_dir {
            continue;
        }
        let p = parent_slash_path(&ev.local_path);
        if !protected_set.contains(&p) {
            *parent_counts.entry(p).or_insert(0) += 1;
        }
    }

    let mut collapse_parents: HashSet<String> = HashSet::new();
    for (p, cnt) in parent_counts {
        if cnt >= BULK_CREATE_COLLAPSE_THRESHOLD {
            collapse_parents.insert(p);
        }
    }

    if !collapse_parents.is_empty() {
        let mut emitted: HashSet<String> = HashSet::new();
        let mut collapsed = Vec::with_capacity(creates.len());
        for ev in creates {
            if !ev.is_dir {
                let lp_parent = parent_slash_path(&ev.local_path);
                if collapse_parents.contains(&lp_parent) {
                    let cp_parent = if ev.cloud_rel_path.is_empty() {
                        String::new()
                    } else {
                        parent_slash_path(&ev.cloud_rel_path)
                    };
                    if !cp_parent.is_empty() && protected_set.contains(&cp_parent) {
                        collapsed.push(ev);
                        continue;
                    }
                    if emitted.insert(lp_parent.clone()) {
                        collapsed.push(DownstreamChangeEvent {
                            action: "create".to_string(),
                            media_kind: "folder".to_string(),
                            is_dir: true,
                            cloud_rel_path: cp_parent,
                            local_path: lp_parent,
                            file_size: 0,
                        });
                    }
                    continue;
                }
            }
            collapsed.push(ev);
        }
        // Dedup & re-prune in case both Show and Show/Season 1 collapsed
        let mut final_creates = Vec::with_capacity(collapsed.len());
        let mut seen_create: HashSet<String> = HashSet::new();
        for ev in collapsed {
            if seen_create.insert(ev.local_path.clone()) {
                final_creates.push(ev);
            }
        }
        creates = prune_ancestors(final_creates);
    }

    let mut out = Vec::with_capacity(deletes.len() + creates.len() + others.len());
    out.extend(deletes);
    out.extend(creates);
    out.extend(others);
    out
}

pub fn optimize_deep_refresh_paths(
    paths: &HashSet<String>,
    protected_roots: &[String],
) -> Vec<String> {
    let mut protected_set: HashSet<String> = HashSet::new();
    protected_set.insert(String::new());
    protected_set.insert("/".to_string());
    for r in protected_roots {
        let n = norm_slash_path(r);
        if !n.is_empty() {
            protected_set.insert(n);
        }
    }

    let mut norm_paths: Vec<String> = paths
        .iter()
        .map(|p| norm_slash_path(p))
        .filter(|p| !p.is_empty())
        .collect();
    norm_paths.sort();
    norm_paths.dedup();

    let mut parent_counts: HashMap<String, usize> = HashMap::new();
    for p in &norm_paths {
        let parent = parent_slash_path(p);
        if !protected_set.contains(&parent) {
            *parent_counts.entry(parent).or_insert(0) += 1;
        }
    }

    let mut collapsed: Vec<String> = Vec::new();
    for p in norm_paths {
        let parent = parent_slash_path(&p);
        if parent_counts.get(&parent).copied().unwrap_or(0) >= BULK_CREATE_COLLAPSE_THRESHOLD {
            collapsed.push(parent);
        } else {
            collapsed.push(p);
        }
    }
    collapsed.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    collapsed.dedup();

    let mut kept: Vec<String> = Vec::new();
    for cand in collapsed {
        if !kept.iter().any(|anc| is_strict_descendant_path(&cand, anc)) {
            kept.push(cand);
        }
    }
    kept
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct WeChatTokenKey {
    proxy: String,
    corpid: String,
    appsecret: String,
}

impl std::fmt::Debug for WeChatTokenKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WeChatTokenKey")
            .field("proxy", &self.proxy)
            .field("corpid", &self.corpid)
            .field("appsecret", &"[REDACTED]")
            .finish()
    }
}

#[derive(Clone)]
struct CachedWeChatToken {
    access_token: String,
    expires_at: Instant,
}

impl std::fmt::Debug for CachedWeChatToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedWeChatToken")
            .field("access_token", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

type LocalProbeResult = std::result::Result<bool, String>;
type InFlightLocalProbes = Arc<Mutex<HashMap<String, watch::Receiver<Option<LocalProbeResult>>>>>;

struct InFlightLocalProbeGuard {
    map: InFlightLocalProbes,
    key: String,
    tx: Option<watch::Sender<Option<LocalProbeResult>>>,
}

impl InFlightLocalProbeGuard {
    fn finish(mut self, res: LocalProbeResult) {
        self.map.lock().remove(&self.key);
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(res));
        }
    }
}

impl Drop for InFlightLocalProbeGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            self.map.lock().remove(&self.key);
            let _ = tx.send(Some(Err("blocking probe task panicked".to_string())));
        }
    }
}

#[derive(Clone)]
pub struct IntegrationDispatcher {
    pub lan_client: Client,
    in_flight_local_probes: InFlightLocalProbes,
    outbound_policy: Arc<RwLock<OutboundPolicy>>,
    wechat_token_cache: Arc<RwLock<HashMap<WeChatTokenKey, CachedWeChatToken>>>,
    wechat_token_locks: Arc<Mutex<HashMap<WeChatTokenKey, Arc<tokio::sync::Mutex<()>>>>>,
    #[cfg(test)]
    telegram_api_base: Option<String>,
}

impl IntegrationDispatcher {
    const MAX_CONCURRENT_EMBY_SERVERS: usize = 8;
    const MAX_CONCURRENT_EMBY_DEEP_REFRESHES: usize = 4;
    const MAX_CONCURRENT_EMBY_ITEM_REFRESHES: usize = 4;
    const MAX_CONCURRENT_WEBHOOK_TARGETS: usize = 8;
    const MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET: usize = 4;
    const WECHAT_TOKEN_REFRESH_MARGIN_SECS: u64 = 300;
    const WECHAT_TOKEN_DEFAULT_EXPIRES_IN_SECS: u64 = 7200;
    const WECHAT_TOKEN_CACHE_MAX_ENTRIES: usize = 64;

    #[allow(dead_code)]
    pub fn new() -> Result<Self> {
        Self::new_with_policy(false, &[])
    }

    pub fn new_with_policy(block_private_outbound: bool, allowlist: &[String]) -> Result<Self> {
        let outbound_policy = Arc::new(RwLock::new(OutboundPolicy::from_config_and_env(
            block_private_outbound,
            allowlist,
        )));
        let resolver = Arc::new(ValidatingDnsResolver::new(outbound_policy.clone()));
        let lan_client = Client::builder()
            .no_proxy()
            .redirect(build_redirect_policy(outbound_policy.clone()))
            .dns_resolver(resolver)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .user_agent("StrmFlow-Dispatcher/0.2.0")
            .build()?;
        Ok(Self {
            lan_client,
            in_flight_local_probes: Arc::new(Mutex::new(HashMap::new())),
            outbound_policy,
            wechat_token_cache: Arc::new(RwLock::new(HashMap::new())),
            wechat_token_locks: Arc::new(Mutex::new(HashMap::new())),
            #[cfg(test)]
            telegram_api_base: None,
        })
    }

    #[cfg(test)]
    fn with_telegram_api_base(mut self, base: impl Into<String>) -> Self {
        self.telegram_api_base = Some(base.into());
        self
    }

    pub fn update_outbound_policy(&self, block_private_outbound: bool, allowlist: &[String]) {
        *self.outbound_policy.write() =
            OutboundPolicy::from_config_and_env(block_private_outbound, allowlist);
    }

    pub fn validate_outbound_url(&self, raw_url: &str) -> Result<url::Url> {
        self.outbound_policy.read().validate_url(raw_url)
    }

    pub fn apply_prefix_rules(input: &str, rules: &[PathRule]) -> String {
        let norm = input.replace('\\', "/");
        for r in rules {
            let from = r.from_prefix.trim().replace('\\', "/");
            if !from.is_empty() && norm.starts_with(&from) {
                let to = r.to_prefix.trim().replace('\\', "/");
                return format!("{}{}", to.trim_end_matches('/'), &norm[from.len()..]);
            }
        }
        norm
    }

    pub fn apply_regex_rules(input: &str, rules: &[RegexMappingRule]) -> (String, bool) {
        let mut cur = input.replace('\\', "/");
        let mut matched = false;
        for r in rules {
            let pat = r.regex.trim();
            if pat.is_empty() {
                continue;
            }
            if let Ok(re) = Regex::new(pat) {
                if re.is_match(&cur) {
                    cur = re.replace_all(&cur, r.replacement.as_str()).to_string();
                    matched = true;
                }
            }
        }
        (cur, matched)
    }

    pub fn apply_combined_mappings(
        input: &str,
        shared_regex: &[RegexMappingRule],
        own_regex: &[RegexMappingRule],
        prefix_rules: &[PathRule],
    ) -> (String, bool) {
        let (s1, m1) = Self::apply_regex_rules(input, shared_regex);
        let (s2, m2) = Self::apply_regex_rules(&s1, own_regex);
        let s3 = Self::apply_prefix_rules(&s2, prefix_rules);
        let m3 = s3 != s2;
        (s3, m1 || m2 || m3)
    }

    fn parent_dir_str(path_or_dir: &str) -> String {
        let norm = path_or_dir.replace('\\', "/");
        Path::new(&norm)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| "/".to_string())
    }

    // ---------------- Cloud Mount Health Probe (`掉盘检测`) ----------------
    async fn probe_local_with_timeout<F>(
        &self,
        sign_file: &str,
        timeout: Duration,
        probe_fn: F,
    ) -> Result<String>
    where
        F: FnOnce() -> bool + Send + 'static,
    {
        let key = sign_file.to_string();
        let mut rx = {
            let mut map = self.in_flight_local_probes.lock();
            if let Some(existing) = map.get(&key) {
                existing.clone()
            } else {
                let (tx, rx) = watch::channel(None);
                map.insert(key.clone(), rx.clone());
                let guard = InFlightLocalProbeGuard {
                    map: Arc::clone(&self.in_flight_local_probes),
                    key,
                    tx: Some(tx),
                };
                tokio::task::spawn_blocking(move || {
                    let exists = probe_fn();
                    guard.finish(Ok(exists));
                });
                rx
            }
        };

        let result = match tokio::time::timeout(timeout, rx.wait_for(|v| v.is_some())).await {
            Ok(Ok(val)) => match val.as_ref() {
                Some(Ok(true)) => Ok(format!("本地标志文件正常 ({})", sign_file)),
                Some(Ok(false)) => bail!("本地标志文件不存在（疑似掉盘）: {}", sign_file),
                Some(Err(e)) => bail!("本地标志文件检测任务异常 ({}): {}", sign_file, e),
                None => bail!("本地标志文件检测任务异常 ({}): empty result", sign_file),
            },
            Ok(Err(e)) => bail!("本地标志文件检测任务异常 ({}): {}", sign_file, e),
            Err(_) => bail!(
                "本地标志文件检测超时（{}s，疑似挂载卡死）: {}",
                timeout.as_secs(),
                sign_file
            ),
        };
        result
    }

    async fn check_local_sign_file_with_timeout(
        &self,
        sign_file: &str,
        timeout: Duration,
    ) -> Result<String> {
        let sign_path = std::path::PathBuf::from(sign_file);
        self.probe_local_with_timeout(sign_file, timeout, move || sign_path.exists())
            .await
    }

    pub async fn check_mount_rule(&self, rule: &CloudStatusRule) -> Result<String> {
        self.check_mount_rule_with_timeout(rule, Duration::from_secs(12))
            .await
    }

    pub(crate) async fn check_mount_rule_with_timeout(
        &self,
        rule: &CloudStatusRule,
        local_timeout: Duration,
    ) -> Result<String> {
        let mut checks = Vec::new();
        if !rule.sign_file.trim().is_empty() {
            let msg = self
                .check_local_sign_file_with_timeout(rule.sign_file.trim(), local_timeout)
                .await?;
            checks.push(msg);
        }
        if !rule.sign_file_url.trim().is_empty() {
            let sign_url = rule.sign_file_url.trim();
            self.validate_outbound_url(sign_url)?;
            let resp = self
                .lan_client
                .get(sign_url)
                .timeout(Duration::from_secs(12))
                .send()
                .await?;
            if !resp.status().is_success() && !resp.status().is_redirection() {
                bail!(
                    "远程标志 URL 探活失败 HTTP {} ({})",
                    resp.status(),
                    rule.sign_file_url
                );
            }
            checks.push(format!("远程标志 URL 正常 (HTTP {})", resp.status()));
        }
        if checks.is_empty() {
            bail!("掉盘检测规则 '{}' 未填写标志文件路径或 URL", rule.name);
        }
        Ok(checks.join("；"))
    }

    // ---------------- Rclone VFS Pipeline ----------------
    pub const MAX_RCLONE_REFRESH_DIRS: usize = 40;
    pub const MAX_ALIST_REFRESH_DIRS: usize = 40;
    pub const CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE: usize = 20;

    pub fn plan_rclone_refreshes(
        shared_regex: &[RegexMappingRule],
        target: &RcloneTarget,
        hints: &[RcloneRefreshHint],
    ) -> Vec<(String, bool)> {
        let has_mapping_rules = !shared_regex.is_empty()
            || !target.regex_mappings.is_empty()
            || !target.mappings.is_empty();
        let mut by_dir: HashMap<String, bool> = HashMap::new();
        for h in hints {
            let (mapped, matched) = Self::apply_combined_mappings(
                &h.path,
                shared_regex,
                &target.regex_mappings,
                &target.mappings,
            );
            // Multi-drive safety: when mapping rules are configured on this Rclone target/shared set,
            // skip paths that did not match any mapping rule so foreign-drive paths are never refreshed.
            if has_mapping_rules && !matched {
                continue;
            }
            let parent = Self::parent_dir_str(&mapped).trim_matches('/').to_string();
            // Refresh parent directory non-recursively so large library roots never trigger full recursive walks
            by_dir.entry(parent).or_insert(false);

            // For alive/moved-in directories, recursively refresh only nested show/season subtrees
            // (depth >= 2, i.e., contains '/'). Shallow top-level library roots (e.g. "Anime", "Movie")
            // stay non-recursive to prevent accidental whole-library VFS scans.
            if h.is_dir && !h.is_deleted {
                let self_dir = mapped.trim_matches('/').to_string();
                if !self_dir.is_empty() {
                    if self_dir.contains('/') {
                        by_dir.insert(self_dir, true);
                    } else {
                        by_dir.entry(self_dir).or_insert(false);
                    }
                }
            }
        }

        let mut recursive_dirs: Vec<String> = by_dir
            .iter()
            .filter_map(|(d, &rec)| if rec { Some(d.clone()) } else { None })
            .collect();
        recursive_dirs.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));

        let mut kept_recursive: Vec<String> = Vec::new();
        for d in recursive_dirs {
            let covered = kept_recursive.iter().any(|anc| {
                if anc.is_empty() {
                    !d.is_empty()
                } else {
                    d.starts_with(&format!("{}/", anc))
                }
            });
            if !covered {
                kept_recursive.push(d);
            }
        }

        let mut non_rec: Vec<String> = by_dir
            .into_iter()
            .filter_map(|(d, rec)| if !rec { Some(d) } else { None })
            .filter(|d| {
                !kept_recursive.iter().any(|anc| {
                    if anc.is_empty() {
                        !d.is_empty()
                    } else {
                        d == anc || d.starts_with(&format!("{}/", anc))
                    }
                })
            })
            .collect();

        // If a massive cross-directory storm produces too many non-recursive directories,
        // fold >= 3 sibling directories under the same non-empty parent into that parent.
        if kept_recursive.len() + non_rec.len() > Self::MAX_RCLONE_REFRESH_DIRS {
            let mut by_parent: HashMap<String, Vec<String>> = HashMap::new();
            for d in non_rec {
                let p = Self::parent_dir_str(&d).trim_matches('/').to_string();
                by_parent.entry(p).or_default().push(d);
            }
            let mut folded = HashSet::new();
            for (p, children) in by_parent {
                if !p.is_empty() && children.len() >= 3 {
                    folded.insert(p);
                } else {
                    for c in children {
                        folded.insert(c);
                    }
                }
            }
            non_rec = folded.into_iter().collect();
        }

        let mut out: Vec<(String, bool)> = kept_recursive.iter().map(|d| (d.clone(), true)).collect();
        non_rec.sort();
        for d in non_rec {
            out.push((d, false));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));

        // Hard cap to prevent unbounded Rclone RC flooding while holding drive_lock
        if out.len() > Self::MAX_RCLONE_REFRESH_DIRS {
            out.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| a.0.matches('/').count().cmp(&b.0.matches('/').count()))
                    .then_with(|| a.0.cmp(&b.0))
            });
            out.truncate(Self::MAX_RCLONE_REFRESH_DIRS);
            out.sort_by(|a, b| a.0.cmp(&b.0));
        }
        out
    }

    pub async fn notify_rclone(
        &self,
        shared_regex: &[RegexMappingRule],
        targets: &[RcloneTarget],
        hints: &[RcloneRefreshHint],
        force_sync_wait: bool,
    ) -> Vec<String> {
        let mut logs = Vec::new();
        if hints.is_empty() {
            return logs;
        }
        for target in targets.iter().filter(|t| t.enabled && !t.host.trim().is_empty()) {
            let planned = Self::plan_rclone_refreshes(shared_regex, target, hints);
            if planned.is_empty() {
                continue;
            }
            let sync_mode = force_sync_wait || target.wait_sync;
            let ep = if target.endpoint.trim().is_empty() {
                "/vfs/refresh"
            } else {
                target.endpoint.trim()
            };
            let base_ep = format!(
                "{}/{}",
                target.host.trim_end_matches('/'),
                ep.trim_start_matches('/')
            );
            let url = if sync_mode || base_ep.contains("_async=") {
                base_ep
            } else if base_ep.contains('?') {
                format!("{}&_async=true", base_ep)
            } else {
                format!("{}?_async=true", base_ep)
            };
            if let Err(e) = self.validate_outbound_url(&url) {
                logs.push(format!("Rclone [{}] URL 校验失败: {}", target.name, e));
                continue;
            }

            let timeout = Duration::from_secs(target.timeout_seconds.clamp(5, 180));
            let client = self.lan_client.clone();
            let t_name = target.name.clone();
            let t_user = target.username.clone();
            let t_pass = target.password.clone();
            let target_logs: Vec<String> = stream::iter(planned)
                .map(|(dir, recursive)| {
                    let client = client.clone();
                    let url = url.clone();
                    let t_name = t_name.clone();
                    let t_user = t_user.clone();
                    let t_pass = t_pass.clone();
                    async move {
                        let mut req = client
                            .post(&url)
                            .timeout(timeout)
                            .json(&json!({
                                "dir": dir,
                                "recursive": if recursive { "true" } else { "false" }
                            }));
                        if !t_user.is_empty() {
                            req = req.basic_auth(&t_user, Some(&t_pass));
                        }
                        match req.send().await {
                            Ok(r) if r.status().is_success() => format!(
                                "Rclone [{}] 刷新成功 dir='{}' (recursive={}, sync={})",
                                t_name, dir, recursive, sync_mode
                            ),
                            Ok(r) => format!(
                                "Rclone [{}] HTTP {} dir='{}'",
                                t_name,
                                r.status(),
                                dir
                            ),
                            Err(e) => format!("Rclone [{}] 请求异常: {}", t_name, e),
                        }
                    }
                })
                .buffer_unordered(4)
                .collect()
                .await;
            logs.extend(target_logs);
        }
        logs
    }

    pub async fn test_or_full_refresh_rclone(
        &self,
        target: &RcloneTarget,
        full_refresh: bool,
    ) -> Result<String> {
        let ep = if full_refresh {
            if target.endpoint.trim().is_empty() {
                "/vfs/refresh"
            } else {
                target.endpoint.trim()
            }
        } else {
            "/rc/noop"
        };
        let url = format!(
            "{}/{}",
            target.host.trim_end_matches('/'),
            ep.trim_start_matches('/')
        );
        self.validate_outbound_url(&url)?;
        let payload = if full_refresh {
            json!({ "dir": "", "recursive": "true", "_async": true })
        } else {
            json!({ "ping": "strmflow" })
        };
        let mut req = self
            .lan_client
            .post(&url)
            .timeout(Duration::from_secs(target.timeout_seconds.clamp(5, 120)))
            .json(&payload);
        if !target.username.is_empty() {
            req = req.basic_auth(&target.username, Some(&target.password));
        }
        let resp = req.send().await?;
        let status = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            tracing::warn!(
                target_name = %target.name,
                status = status.as_u16(),
                body_snippet = %truncate_body_for_log(&txt, 256),
                "Rclone request returned non-success status"
            );
            bail!("Rclone [{}] 返回 HTTP {}", target.name, status);
        }
        Ok(if full_refresh {
            format!("Rclone [{}] 已触发全盘强制刷新", target.name)
        } else {
            format!("Rclone [{}] RC 连通正常 ({})", target.name, status)
        })
    }

    // ---------------- Alist 302 Cache Refresh Pipeline ----------------
    pub fn plan_alist_refreshes(
        target: &AlistTarget,
        cloud_full_paths: &[(String, bool)],
    ) -> Vec<String> {
        let has_mapping_rules = !target.regex_mappings.is_empty() || !target.mappings.is_empty();
        let mut dirs = HashSet::new();
        for (cp, is_dir) in cloud_full_paths {
            let (mapped, matched) = Self::apply_combined_mappings(
                cp,
                &[],
                &target.regex_mappings,
                &target.mappings,
            );
            if has_mapping_rules && !matched {
                continue;
            }
            let mut parent = Self::parent_dir_str(&mapped);
            if !parent.starts_with('/') {
                parent = format!("/{}", parent);
            }
            dirs.insert(parent);
            if *is_dir {
                let mut self_dir = mapped.trim_end_matches('/').to_string();
                if !self_dir.starts_with('/') {
                    self_dir = format!("/{}", self_dir);
                }
                if self_dir != "/" {
                    dirs.insert(self_dir);
                }
            }
        }
        let mut out: Vec<String> = dirs.into_iter().collect();
        out.sort_by(|a, b| {
            a.matches('/')
                .count()
                .cmp(&b.matches('/').count())
                .then_with(|| a.cmp(b))
        });
        if out.len() > Self::MAX_ALIST_REFRESH_DIRS {
            out.truncate(Self::MAX_ALIST_REFRESH_DIRS);
        }
        out.sort();
        out
    }

    pub async fn notify_alist(
        &self,
        targets: &[AlistTarget],
        cloud_full_paths: &[(String, bool)],
    ) -> Vec<String> {
        let mut logs = Vec::new();
        if cloud_full_paths.is_empty() {
            return logs;
        }
        for target in targets.iter().filter(|t| t.enabled && !t.host.trim().is_empty()) {
            let dirs = Self::plan_alist_refreshes(target, cloud_full_paths);
            if dirs.is_empty() {
                continue;
            }
            let url = format!("{}/api/fs/list", target.host.trim_end_matches('/'));
            if let Err(e) = self.validate_outbound_url(&url) {
                logs.push(format!("Alist [{}] URL 校验失败: {}", target.name, e));
                continue;
            }
            let timeout = Duration::from_secs(target.timeout_seconds.clamp(5, 120));
            let client = self.lan_client.clone();
            let t_name = target.name.clone();
            let t_token = target.token.trim().to_string();
            let target_logs: Vec<String> = stream::iter(dirs)
                .map(|dir| {
                    let client = client.clone();
                    let url = url.clone();
                    let t_name = t_name.clone();
                    let t_token = t_token.clone();
                    async move {
                        let mut req = client
                            .post(&url)
                            .timeout(timeout)
                            .json(&json!({
                                "path": dir,
                                "password": "",
                                "page": 1,
                                "per_page": 1,
                                "refresh": true
                            }));
                        if !t_token.is_empty() {
                            req = req.header("Authorization", &t_token);
                        }
                        match req.send().await {
                            Ok(r) if r.status().is_success() => {
                                format!("Alist [{}] 刷新目录缓存 '{}'", t_name, dir)
                            }
                            Ok(r) => {
                                format!("Alist [{}] HTTP {} on '{}'", t_name, r.status(), dir)
                            }
                            Err(e) => format!("Alist [{}] 异常: {}", t_name, e),
                        }
                    }
                })
                .buffer_unordered(4)
                .collect()
                .await;
            logs.extend(target_logs);
        }
        logs
    }

    pub async fn test_alist(&self, target: &AlistTarget) -> Result<String> {
        let url = format!("{}/api/public/settings", target.host.trim_end_matches('/'));
        self.validate_outbound_url(&url)?;
        let resp = self
            .lan_client
            .get(&url)
            .timeout(Duration::from_secs(15))
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let txt = resp.text().await.unwrap_or_default();
            tracing::warn!(
                target_name = %target.name,
                status = status.as_u16(),
                body_snippet = %truncate_body_for_log(&txt, 256),
                "Alist test returned non-success status"
            );
            bail!("Alist HTTP {}", status);
        }
        let val: serde_json::Value = resp.json().await.unwrap_or_default();
        let ver = val
            .pointer("/data/version")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        Ok(format!("Alist [{}] 连接成功（版本: {}）", target.name, ver))
    }

    // ---------------- Symedia Full Emby Plugin Engine ----------------
    pub async fn test_emby_server(&self, srv: &EmbyServerConfig) -> Result<EmbyTestResult> {
        let base = srv.host.trim().trim_end_matches('/');
        let key = srv.api_key.trim();
        if base.is_empty() || key.is_empty() {
            bail!("请先填写 Emby 地址与 API Key");
        }
        let info_url = format!("{}/emby/System/Info", base);
        self.validate_outbound_url(&info_url)?;
        let info_resp = self
            .lan_client
            .get(&info_url)
            .query(&[("api_key", key)])
            .timeout(Duration::from_secs(15))
            .send()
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
            bail!("连接 Emby 失败: HTTP {}", info_status);
        }
        let info: serde_json::Value = info_resp.json().await?;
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
        let os_name = info
            .get("OperatingSystemDisplayName")
            .or_else(|| info.get("OperatingSystem"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();

        let mut libraries = Vec::new();
        let vf_url = format!("{}/emby/Library/VirtualFolders", base);
        self.validate_outbound_url(&vf_url)?;
        if let Ok(vf_resp) = self
            .lan_client
            .get(&vf_url)
            .query(&[("api_key", key)])
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            if let Ok(arr) = vf_resp.json::<Vec<serde_json::Value>>().await {
                for item in arr {
                    let name = item
                        .get("Name")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let item_id = item
                        .get("ItemId")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let locations = item
                        .get("Locations")
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    libraries.push(EmbyLibraryBrief {
                        name,
                        item_id,
                        locations,
                    });
                }
            }
        }

        Ok(EmbyTestResult {
            server_name,
            version,
            operating_system: os_name,
            libraries,
        })
    }

    pub async fn notify_emby_changes(
        &self,
        servers: &[EmbyServerConfig],
        events: &[DownstreamChangeEvent],
        protected_roots: &[String],
    ) -> Vec<String> {
        let mut logs = Vec::new();
        if events.is_empty() {
            return logs;
        }
        let optimized = optimize_downstream_events(events, protected_roots);
        if optimized.is_empty() {
            return logs;
        }

        let mut server_jobs = Vec::new();
        for srv in servers
            .iter()
            .filter(|s| s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty())
        {
            let mut updates = Vec::new();
            let mut deep_refresh_paths = HashSet::new();
            let mapped_protected: Vec<String> = protected_roots
                .iter()
                .map(|r| Self::apply_prefix_rules(r, &srv.path_mappings))
                .collect();

            for ev in &optimized {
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
                let mapped_path = Self::apply_prefix_rules(&ev.local_path, &srv.path_mappings);
                let update_type = match ev.action.as_str() {
                    "delete" => "Deleted",
                    "create" => "Created",
                    _ => "Modified",
                };
                updates.push(json!({
                    "Path": mapped_path,
                    "UpdateType": update_type,
                }));

                if ev.action == "update_meta" || ev.action == "wash_upgrade" {
                    let target_for_item = if ev.media_kind == "metadata" {
                        parent_slash_path(&mapped_path)
                    } else {
                        mapped_path
                    };
                    deep_refresh_paths.insert(target_for_item);
                }
            }

            let optimized_deep = optimize_deep_refresh_paths(&deep_refresh_paths, &mapped_protected);
            if updates.is_empty() && optimized_deep.is_empty() {
                continue;
            }
            server_jobs.push((srv.clone(), updates, optimized_deep));
        }

        let raw_event_count = events.len();
        let mut per_server_logs: Vec<(usize, Vec<String>)> =
            stream::iter(server_jobs.into_iter().enumerate())
                .map(|(srv_idx, (srv, updates, optimized_deep))| async move {
                    let mut srv_logs = Vec::new();

                    // Honor Symedia's `time_delay` (通知延迟秒数) concurrently per server
                    if srv.time_delay > 0 {
                        tokio::time::sleep(Duration::from_secs(srv.time_delay.min(60))).await;
                    }

                    if !updates.is_empty() {
                        let url = format!(
                            "{}/emby/Library/Media/Updated?api_key={}",
                            srv.host.trim_end_matches('/'),
                            srv.api_key.trim()
                        );
                        if let Err(e) = self.validate_outbound_url(&url) {
                            srv_logs.push(format!("Emby [{}] URL 校验失败: {}", srv.name, e));
                            return (srv_idx, srv_logs);
                        }
                        match self
                            .lan_client
                            .post(&url)
                            .json(&json!({ "Updates": updates }))
                            .send()
                            .await
                        {
                            Ok(r) if r.status().is_success() => {
                                srv_logs.push(format!(
                                    "Emby [{}] 已通知扫库 ({} 条变更 / 原始 {} 条, 延迟 {}s)",
                                    srv.name,
                                    updates.len(),
                                    raw_event_count,
                                    srv.time_delay
                                ));
                            }
                            Ok(r) => {
                                srv_logs.push(format!("Emby [{}] HTTP {}", srv.name, r.status()))
                            }
                            Err(e) => srv_logs.push(format!("Emby [{}] 异常: {}", srv.name, e)),
                        }
                    }

                    if !optimized_deep.is_empty() {
                        let srv_ref = &srv;
                        let mut deep_logs: Vec<(usize, Option<String>)> =
                            stream::iter(optimized_deep.into_iter().enumerate())
                                .map(|(deep_idx, p)| async move {
                                    let res = self
                                        .force_refresh_single_server(srv_ref, &p, true, false)
                                        .await
                                        .ok();
                                    (deep_idx, res)
                                })
                                .buffer_unordered(Self::MAX_CONCURRENT_EMBY_DEEP_REFRESHES)
                                .collect()
                                .await;
                        deep_logs.sort_by_key(|(idx, _)| *idx);
                        srv_logs.extend(deep_logs.into_iter().filter_map(|(_, msg)| msg));
                    }

                    (srv_idx, srv_logs)
                })
                .buffer_unordered(Self::MAX_CONCURRENT_EMBY_SERVERS)
                .collect()
                .await;

        per_server_logs.sort_by_key(|(idx, _)| *idx);
        for (_, srv_logs) in per_server_logs {
            logs.extend(srv_logs);
        }
        logs
    }

    pub async fn manual_force_refresh_emby(
        &self,
        servers: &[EmbyServerConfig],
        server_id: Option<&str>,
        target_path: &str,
        replace_all_metadata: bool,
        replace_all_images: bool,
    ) -> Result<Vec<String>> {
        let active: Vec<EmbyServerConfig> = servers
            .iter()
            .filter(|s| {
                s.enabled
                    && !s.host.trim().is_empty()
                    && server_id.map(|id| id == s.id).unwrap_or(true)
            })
            .cloned()
            .collect();
        if active.is_empty() {
            bail!("未找到已启用的 Emby 服务器配置，请先在「Emby 媒体库插件」页启用并保存");
        }
        let outcomes: Vec<Result<String>> = stream::iter(active)
            .map(|srv| async move {
                let mapped = Self::apply_prefix_rules(target_path, &srv.path_mappings);
                self.force_refresh_single_server(
                    &srv,
                    &mapped,
                    replace_all_images,
                    replace_all_metadata,
                )
                .await
            })
            .buffered(Self::MAX_CONCURRENT_EMBY_SERVERS)
            .collect()
            .await;
        outcomes.into_iter().collect()
    }

    async fn force_refresh_single_server(
        &self,
        srv: &EmbyServerConfig,
        emby_path: &str,
        replace_images: bool,
        replace_metadata: bool,
    ) -> Result<String> {
        let base = srv.host.trim_end_matches('/');
        let key = srv.api_key.trim();

        let lookup_url = format!("{}/emby/Items", base);
        self.validate_outbound_url(&lookup_url)?;
        let resp = self
            .lan_client
            .get(&lookup_url)
            .query(&[
                ("api_key", key),
                ("Recursive", "true"),
                ("Path", emby_path),
                ("Fields", "Path"),
            ])
            .send()
            .await?;

        if resp.status().is_success() {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                if let Some(items) = val.get("Items").and_then(|v| v.as_array()) {
                    if !items.is_empty() {
                        let item_ids: Vec<String> = items
                            .iter()
                            .filter_map(|it| it.get("Id").and_then(|v| v.as_str()).map(|s| s.to_string()))
                            .collect();
                        let refresh_outcomes: Vec<Result<Option<String>>> = stream::iter(item_ids)
                            .map(|id| async move {
                                let refresh_url = format!("{}/emby/Items/{}/Refresh", base, id);
                                self.validate_outbound_url(&refresh_url)?;
                                let r = self
                                    .lan_client
                                    .post(&refresh_url)
                                    .query(&[
                                        ("api_key", key),
                                        ("Recursive", "true"),
                                        ("MetadataRefreshMode", "FullRefresh"),
                                        ("ImageRefreshMode", "FullRefresh"),
                                        (
                                            "ReplaceAllMetadata",
                                            if replace_metadata { "true" } else { "false" },
                                        ),
                                        (
                                            "ReplaceAllImages",
                                            if replace_images { "true" } else { "false" },
                                        ),
                                    ])
                                    .send()
                                    .await?;
                                if r.status().is_success() {
                                    Ok(Some(id))
                                } else {
                                    Ok(None)
                                }
                            })
                            .buffered(Self::MAX_CONCURRENT_EMBY_ITEM_REFRESHES)
                            .collect()
                            .await;
                        let mut refreshed_ids = Vec::new();
                        for outcome in refresh_outcomes {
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
            }
        }

        let upd_url = format!("{}/emby/Library/Media/Updated?api_key={}", base, key);
        self.validate_outbound_url(&upd_url)?;
        let r = self
            .lan_client
            .post(&upd_url)
            .json(&json!({
                "Updates": [{ "Path": emby_path, "UpdateType": "Modified" }]
            }))
            .send()
            .await?;
        if !r.status().is_success() {
            bail!("Emby [{}] 刷新失败 HTTP {}", srv.name, r.status());
        }
        Ok(format!(
            "Emby [{}] 已通过 /Library/Media/Updated 触发局部扫描 '{}'",
            srv.name, emby_path
        ))
    }

    /// Fetches Emby library counts, latest poster-bearing items, and a normalized title -> poster map
    /// so the StrmFlow Dashboard can display both the live Emby Poster Wall and poster thumbnails on activity events.
    pub async fn fetch_emby_dashboard_snapshot(
        &self,
        servers: &[EmbyServerConfig],
        limit_per_server: usize,
    ) -> (
        Vec<EmbyLibrarySummary>,
        Vec<EmbyPosterItem>,
        HashMap<String, (String, Option<String>)>,
    ) {
        let enabled_servers: Vec<EmbyServerConfig> = servers
            .iter()
            .filter(|s| s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty())
            .cloned()
            .collect();

        let per_server_results: Vec<
            Option<(
                EmbyLibrarySummary,
                Vec<EmbyPosterItem>,
                Vec<(String, (String, Option<String>))>,
            )>,
        > = stream::iter(enabled_servers)
            .map(|srv| async move {
                let base = srv.host.trim().trim_end_matches('/');
                let key = srv.api_key.trim();
                let web_base = if !srv.public_host.trim().is_empty() {
                    srv.public_host.trim().trim_end_matches('/')
                } else {
                    base
                };

                let info_url = format!("{}/emby/System/Info", base);
                if self.validate_outbound_url(&info_url).is_err() {
                    return None;
                }

                let info_fut = async {
                    match self
                        .lan_client
                        .get(&info_url)
                        .query(&[("api_key", key)])
                        .timeout(Duration::from_secs(6))
                        .send()
                        .await
                    {
                        Ok(r) if r.status().is_success() => r.json::<serde_json::Value>().await.ok(),
                        _ => None,
                    }
                };

                let counts_fut = async {
                    let counts_v = self
                        .lan_client
                        .get(format!("{}/emby/Items/Counts", base))
                        .query(&[("api_key", key)])
                        .timeout(Duration::from_secs(6))
                        .send()
                        .await
                        .ok()
                        .and_then(|r| if r.status().is_success() { Some(r) } else { None });
                    match counts_v {
                        Some(r) => r.json::<serde_json::Value>().await.unwrap_or_default(),
                        None => serde_json::Value::Null,
                    }
                };

                let vfolders_fut = async {
                    match self
                        .lan_client
                        .get(format!("{}/emby/Library/VirtualFolders", base))
                        .query(&[("api_key", key)])
                        .timeout(Duration::from_secs(6))
                        .send()
                        .await
                    {
                        Ok(r) if r.status().is_success() => {
                            r.json::<Vec<serde_json::Value>>().await.ok()
                        }
                        _ => None,
                    }
                };

                // Fetch Series & Movies sorted by latest episode/media added desc (DateLastContentAdded),
                // falling back to DateCreated for Movies / newly added Series.
                let items_fut = async {
                    match self
                        .lan_client
                        .get(format!("{}/emby/Items", base))
                        .query(&[
                            ("api_key", key),
                            ("IncludeItemTypes", "Series,Movie"),
                            ("Recursive", "true"),
                            ("SortBy", "DateLastContentAdded,DateCreated,SortName"),
                            ("SortOrder", "Descending"),
                            ("Limit", "300"),
                            (
                                "Fields",
                                "DateCreated,DateLastContentAdded,ProductionYear,CommunityRating,RecursiveItemCount,ChildCount,ImageTags,Path",
                            ),
                        ])
                        .timeout(Duration::from_secs(10))
                        .send()
                        .await
                    {
                        Ok(r) if r.status().is_success() => r.json::<serde_json::Value>().await.ok(),
                        _ => None,
                    }
                };

                let (info_v, counts, vfolders_v, items_v) =
                    tokio::join!(info_fut, counts_fut, vfolders_fut, items_fut);

                let info = info_v?;
                let emby_uid = info
                    .get("Id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let server_name = info
                    .get("ServerName")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&srv.name)
                    .to_string();

                let mut libraries = Vec::new();
                let mut lib_loc_pairs: Vec<(String, String, String)> = Vec::new();
                if let Some(arr) = vfolders_v {
                    for item in arr {
                        let lname = item
                            .get("Name")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let lid = item
                            .get("ItemId")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        let locs: Vec<String> = item
                            .get("Locations")
                            .and_then(|v| v.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        for loc in &locs {
                            lib_loc_pairs.push((
                                loc.trim_end_matches('/').to_string(),
                                lid.clone(),
                                lname.clone(),
                            ));
                        }
                        libraries.push(EmbyLibraryBrief {
                            name: lname,
                            item_id: lid,
                            locations: locs,
                        });
                    }
                }

                let summary = EmbyLibrarySummary {
                    server_id: srv.id.clone(),
                    server_name: if !srv.name.trim().is_empty() {
                        srv.name.clone()
                    } else {
                        server_name.clone()
                    },
                    public_host: web_base.to_string(),
                    emby_server_uid: emby_uid.clone(),
                    movie_count: counts
                        .get("MovieCount")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                    series_count: counts
                        .get("SeriesCount")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                    episode_count: counts
                        .get("EpisodeCount")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                    libraries,
                };

                let mut server_wall: Vec<EmbyPosterItem> = Vec::new();
                let mut server_title_posters: Vec<(String, (String, Option<String>))> = Vec::new();
                if let Some(v) = items_v {
                    if let Some(arr) = v.get("Items").and_then(|x| x.as_array()) {
                        for it in arr {
                            let iid = it
                                .get("Id")
                                .and_then(|x| x.as_str())
                                .unwrap_or_default()
                                .to_string();
                            let name = it
                                .get("Name")
                                .and_then(|x| x.as_str())
                                .unwrap_or_default()
                                .to_string();
                            if iid.is_empty() || name.is_empty() {
                                continue;
                            }
                            let has_primary = it
                                .get("ImageTags")
                                .and_then(|x| x.get("Primary"))
                                .and_then(|x| x.as_str())
                                .map(|s| !s.is_empty())
                                .unwrap_or(false);
                            let poster_url = if has_primary {
                                Some(format!("/api/emby/poster/{}/{}", srv.id, iid))
                            } else {
                                None
                            };
                            let emby_web_url = Some(format!(
                                "{}/web/index.html#!/item?id={}&serverId={}",
                                web_base, iid, emby_uid
                            ));

                            if let Some(ref pu) = poster_url {
                                let norm_k = Self::normalize_media_title_key(&name);
                                if !norm_k.is_empty() {
                                    server_title_posters
                                        .push((norm_k, (pu.clone(), emby_web_url.clone())));
                                }
                                if let Some(p_str) = it.get("Path").and_then(|x| x.as_str()) {
                                    if let Some(folder_seg) =
                                        Path::new(p_str).file_name().and_then(|s| s.to_str())
                                    {
                                        let folder_key =
                                            Self::normalize_media_title_key(folder_seg);
                                        if !folder_key.is_empty() {
                                            server_title_posters.push((
                                                folder_key,
                                                (pu.clone(), emby_web_url.clone()),
                                            ));
                                        }
                                    }
                                }
                            }

                            let path_str = it
                                .get("Path")
                                .and_then(|x| x.as_str())
                                .unwrap_or_default();
                            let (lib_id, lib_name) = lib_loc_pairs
                                .iter()
                                .find(|(loc, _, _)| !loc.is_empty() && path_str.starts_with(loc))
                                .map(|(_, lid, ln)| (lid.clone(), ln.clone()))
                                .unwrap_or_else(|| (String::new(), String::new()));

                            server_wall.push(EmbyPosterItem {
                                server_id: srv.id.clone(),
                                server_name: srv.name.clone(),
                                emby_server_uid: emby_uid.clone(),
                                item_id: iid,
                                name,
                                item_type: it
                                    .get("Type")
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("Series")
                                    .to_string(),
                                year: it.get("ProductionYear").and_then(|x| x.as_i64()),
                                rating: it.get("CommunityRating").and_then(|x| x.as_f64()),
                                child_count: it
                                    .get("RecursiveItemCount")
                                    .or_else(|| it.get("ChildCount"))
                                    .and_then(|x| x.as_i64()),
                                library_id: lib_id,
                                library_name: lib_name,
                                date_created: it
                                    .get("DateCreated")
                                    .and_then(|x| x.as_str())
                                    .unwrap_or_default()
                                    .to_string(),
                                has_primary_image: has_primary,
                                poster_url,
                                emby_web_url,
                            });
                        }
                    }
                    // Prioritize items with primary posters using stable sort so Emby's DateLastContentAdded order is preserved
                    server_wall.sort_by(|a, b| b.has_primary_image.cmp(&a.has_primary_image));
                    server_wall.truncate(limit_per_server);
                }

                Some((summary, server_wall, server_title_posters))
            })
            .buffered(Self::MAX_CONCURRENT_EMBY_SERVERS)
            .collect()
            .await;

        let mut summaries = Vec::new();
        let mut latest_items = Vec::new();
        let mut title_poster_map: HashMap<String, (String, Option<String>)> = HashMap::new();

        for (summary, server_wall, server_title_posters) in per_server_results.into_iter().flatten()
        {
            summaries.push(summary);
            latest_items.extend(server_wall);
            for (k, v) in server_title_posters {
                title_poster_map.entry(k).or_insert(v);
            }
        }

        (summaries, latest_items, title_poster_map)
    }

    pub const MAX_EMBY_POSTER_BYTES: usize = 5 * 1024 * 1024;

    pub fn validate_poster_content_type(raw: Option<&str>) -> Result<&'static str> {
        let Some(value) = raw else {
            bail!("Emby 海报缺少 Content-Type 响应头");
        };
        let media_type = value
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        match media_type.as_str() {
            "image/jpeg" => Ok("image/jpeg"),
            "image/png" => Ok("image/png"),
            "image/webp" => Ok("image/webp"),
            "image/gif" => Ok("image/gif"),
            "image/avif" => Ok("image/avif"),
            _ => bail!("不支持的 Emby 海报 Content-Type: {}", value),
        }
    }

    pub async fn proxy_emby_poster(
        &self,
        srv: &EmbyServerConfig,
        item_id: &str,
    ) -> Result<(Vec<u8>, &'static str)> {
        if item_id.is_empty()
            || !item_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            bail!("非法 Emby ItemId");
        }
        let base = srv.host.trim().trim_end_matches('/');
        let key = srv.api_key.trim();
        let url = format!("{}/emby/Items/{}/Images/Primary", base, item_id);
        self.validate_outbound_url(&url)?;
        let mut resp = self
            .lan_client
            .get(&url)
            .query(&[
                ("maxWidth", "340"),
                ("quality", "85"),
                ("api_key", key),
            ])
            .timeout(Duration::from_secs(10))
            .send()
            .await?;
        if !resp.status().is_success() {
            bail!("Emby 海报拉取失败 HTTP {}", resp.status());
        }

        let mut ctype_headers = resp.headers().get_all(reqwest::header::CONTENT_TYPE).iter();
        let first_ctype = ctype_headers.next();
        if ctype_headers.next().is_some() {
            bail!("Emby 海报返回多个 Content-Type 响应头");
        }
        let raw_ctype = first_ctype.and_then(|v| v.to_str().ok());
        let ctype = Self::validate_poster_content_type(raw_ctype)?;

        if let Some(content_len) = resp.content_length() {
            if content_len > Self::MAX_EMBY_POSTER_BYTES as u64 {
                bail!(
                    "Emby 海报响应体过大 ({} bytes > {} bytes)",
                    content_len,
                    Self::MAX_EMBY_POSTER_BYTES
                );
            }
        }

        let initial_cap = resp
            .content_length()
            .map(|len| (len as usize).min(64 * 1024))
            .unwrap_or(0);
        let mut bytes = Vec::with_capacity(initial_cap);
        while let Some(chunk) = resp.chunk().await? {
            if bytes.len().saturating_add(chunk.len()) > Self::MAX_EMBY_POSTER_BYTES {
                bail!(
                    "Emby 海报响应体超过大小限制 ({} bytes)",
                    Self::MAX_EMBY_POSTER_BYTES
                );
            }
            bytes.extend_from_slice(&chunk);
        }

        Ok((bytes, ctype))
    }

    pub fn normalize_media_title_key(raw: &str) -> String {
        let mut s = raw.trim().to_string();
        if s.ends_with(')') && s.len() > 7 {
            if let Some(pos) = s.rfind('(') {
                let inside = &s[pos + 1..s.len() - 1];
                if inside.len() == 4 && inside.chars().all(|c| c.is_ascii_digit()) {
                    s = s[..pos].trim().to_string();
                }
            }
        }
        s.chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, '.' | '_' | '-' | '!' | '！' | '【' | '】' | '「' | '」' | '『' | '』' | ':' | '：' | '～' | '~' | '·'))
            .flat_map(|c| c.to_lowercase())
            .collect()
    }

    // ---------------- Generic Outbound Webhook Pipeline (`gdwatcher` + Custom Headers/Template) ----------------
    pub fn build_clouddrive2_compat_payload(events: &[DownstreamChangeEvent]) -> Option<serde_json::Value> {
        let data: Vec<_> = events
            .iter()
            .filter(|e| e.action == "create" || e.action == "delete")
            .map(|e| {
                json!({
                    "action": e.action,
                    "is_dir": e.is_dir,
                    "source_file": e.cloud_rel_path,
                    "destination_file": "",
                })
            })
            .collect();
        if data.is_empty() {
            return None;
        }
        let ts = chrono::Utc::now().timestamp().to_string();
        Some(json!({
            "device_name": "StrmFlow",
            "user_name": "admin",
            "version": "0.9.8",
            "event_category": "file",
            "event_name": "notify",
            "event_time": ts,
            "send_time": ts,
            "type": "notify",
            "data": data,
        }))
    }

    pub async fn notify_outbound_webhooks(
        &self,
        hooks: &[OutboundWebhookConfig],
        task_name: &str,
        drive_id: &str,
        events: &[DownstreamChangeEvent],
        protected_roots: &[String],
    ) -> Vec<String> {
        let mut logs = Vec::new();
        if events.is_empty() {
            return logs;
        }
        let optimized = optimize_downstream_events(events, protected_roots);
        if optimized.is_empty() {
            return logs;
        }

        let mut hook_jobs = Vec::new();
        for hook in hooks.iter().filter(|h| h.enabled && !h.url.trim().is_empty()) {
            let mut filtered_events = Vec::new();
            for ev in &optimized {
                let (mapped_cp, matched) = Self::apply_combined_mappings(
                    &ev.cloud_rel_path,
                    &[],
                    &hook.regex_mappings,
                    &hook.path_mappings,
                );
                let has_rules = !hook.regex_mappings.is_empty() || !hook.path_mappings.is_empty();
                if has_rules && !matched && !hook.notify_unmatched {
                    continue;
                }
                let mut cloned = ev.clone();
                cloned.cloud_rel_path = mapped_cp;
                filtered_events.push(cloned);
            }
            if filtered_events.is_empty() {
                continue;
            }

            let payloads: Vec<Vec<u8>> = match hook.format {
                WebhookFormat::NativeJson => {
                    let changes_json: Vec<_> = filtered_events
                        .iter()
                        .map(|e| {
                            json!({
                                "action": e.action,
                                "media_kind": e.media_kind,
                                "is_dir": e.is_dir,
                                "cloud_path": e.cloud_rel_path,
                                "local_path": e.local_path,
                                "file_size": e.file_size,
                            })
                        })
                        .collect();
                    vec![serde_json::to_vec(&json!({
                        "event": "strmflow.file_changes",
                        "timestamp": chrono::Utc::now().to_rfc3339(),
                        "task_name": task_name,
                        "drive_id": drive_id,
                        "changes": changes_json,
                    }))
                    .unwrap_or_default()]
                }
                WebhookFormat::Clouddrive2Compat => {
                    let mut chunk_payloads = Vec::new();
                    for chunk in filtered_events.chunks(Self::CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE) {
                        if let Some(val) = Self::build_clouddrive2_compat_payload(chunk) {
                            chunk_payloads.push(serde_json::to_vec(&val).unwrap_or_default());
                        }
                    }
                    if chunk_payloads.is_empty() {
                        continue;
                    }
                    chunk_payloads
                }
                WebhookFormat::CustomTemplate => {
                    let tpl = if hook.custom_body_template.trim().is_empty() {
                        r#"{"action":"{{ACTION}}","path":"{{FILE_PATH}}","is_dir":{{IS_DIR}},"task":"{{TASK_NAME}}"}"#
                    } else {
                        hook.custom_body_template.as_str()
                    };
                    filtered_events
                        .iter()
                        .map(|e| {
                            tpl.replace("{{ACTION}}", &e.action)
                                .replace("{{action}}", &e.action)
                                .replace("{{FILE_PATH}}", &e.cloud_rel_path)
                                .replace("{{path}}", &e.cloud_rel_path)
                                .replace("{{LOCAL_PATH}}", &e.local_path)
                                .replace("{{IS_DIR}}", if e.is_dir { "true" } else { "false" })
                                .replace("{{FILE_SIZE}}", &e.file_size.to_string())
                                .replace("{{TASK_NAME}}", task_name)
                                .into_bytes()
                        })
                        .collect()
                }
            };

            let hook_url = hook.url.trim();
            if let Err(e) = self.validate_outbound_url(hook_url) {
                logs.push(format!("下游管道 [{}] URL 校验失败: {}", hook.name, e));
                continue;
            }

            hook_jobs.push((hook.clone(), payloads));
        }

        let mut per_hook_logs: Vec<(usize, Vec<String>)> =
            stream::iter(hook_jobs.into_iter().enumerate())
                .map(|(hook_idx, (hook, payloads))| async move {
                    let timeout = Duration::from_secs(hook.timeout_seconds.clamp(5, 300));
                    let total_batches = payloads.len();
                    let hook_ref = &hook;
                    let mut batch_logs: Vec<(usize, String)> =
                        stream::iter(payloads.into_iter().enumerate())
                            .map(|(batch_idx, body_bytes)| async move {
                                let mut req = self
                                    .lan_client
                                    .post(hook_ref.url.trim())
                                    .timeout(timeout)
                                    .header("Content-Type", "application/json")
                                    .header("User-Agent", "clouddrive2/0.9.8 StrmFlow/0.2.0");

                                for (hk, hv) in &hook_ref.headers {
                                    if !hk.trim().is_empty() {
                                        req = req.header(hk.trim(), hv.trim());
                                    }
                                }
                                if !hook_ref.secret.trim().is_empty() {
                                    if let Ok(mut mac) =
                                        HmacSha256::new_from_slice(hook_ref.secret.as_bytes())
                                    {
                                        mac.update(&body_bytes);
                                        let sig = mac
                                            .finalize()
                                            .into_bytes()
                                            .iter()
                                            .map(|b| format!("{:02x}", b))
                                            .collect::<String>();
                                        req = req.header(
                                            "X-StrmFlow-Signature",
                                            format!("sha256={}", sig),
                                        );
                                    }
                                }

                                let batch_suffix = if total_batches > 1 {
                                    format!(" (批次 {}/{})", batch_idx + 1, total_batches)
                                } else {
                                    String::new()
                                };
                                let msg = match req.body(body_bytes).send().await {
                                    Ok(r) if r.status().is_success() => {
                                        format!(
                                            "下游管道 [{}] 投递成功{}",
                                            hook_ref.name, batch_suffix
                                        )
                                    }
                                    Ok(r) => format!(
                                        "下游管道 [{}] HTTP {}{}",
                                        hook_ref.name,
                                        r.status(),
                                        batch_suffix
                                    ),
                                    Err(e) => format!(
                                        "下游管道 [{}] 异常{}: {}",
                                        hook_ref.name, batch_suffix, e
                                    ),
                                };
                                (batch_idx, msg)
                            })
                            .buffer_unordered(Self::MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET)
                            .collect()
                            .await;
                    batch_logs.sort_by_key(|(idx, _)| *idx);
                    (
                        hook_idx,
                        batch_logs.into_iter().map(|(_, msg)| msg).collect(),
                    )
                })
                .buffer_unordered(Self::MAX_CONCURRENT_WEBHOOK_TARGETS)
                .collect()
                .await;

        per_hook_logs.sort_by_key(|(idx, _)| *idx);
        for (_, hook_logs) in per_hook_logs {
            logs.extend(hook_logs);
        }
        logs
    }

    // ---------------- Message Push Channels (Telegram / WeChat / Custom) ----------------
    /// Builds a Symedia-style grouped tree summary message for realtime/batch STRM updates
    pub fn format_tree_summary(
        title: &str,
        stats: &SyncExecutionStats,
        events: &[DownstreamChangeEvent],
    ) -> String {
        let mut lines = vec![
            format!("🎬 {}", title),
            format!(
                "任务：{}（模式：{}，耗时：{}ms）",
                stats.task_name, stats.mode, stats.duration_ms
            ),
            format!(
                "统计：+{} STRM | -{} STRM | 整目录直删 {} | 元数据 +{} / -{}",
                stats.strm_created,
                stats.strm_deleted,
                stats.folders_fast_deleted,
                stats.meta_downloaded,
                stats.meta_deleted_or_gc
            ),
        ];

        let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for ev in events.iter().take(30) {
            let p = Path::new(&ev.local_path);
            let dir_label = p
                .parent()
                .and_then(|d| d.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "根目录".to_string());
            let item_name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| ev.local_path.clone());
            let tag = match ev.action.as_str() {
                "create" => "➕",
                "delete" => "🗑️",
                "wash_upgrade" => "♻️",
                _ => "🔄",
            };
            grouped
                .entry(dir_label)
                .or_default()
                .push(format!("  {} {}", tag, item_name));
        }

        if !grouped.is_empty() {
            lines.push("变更明细：".to_string());
            for (folder, items) in grouped.into_iter().take(8) {
                lines.push(format!("📂 {}", folder));
                for it in items.into_iter().take(6) {
                    lines.push(it);
                }
            }
        }
        lines.join("\n")
    }

    fn hit_filter_words(text: &str, filter_words: &str) -> bool {
        for line in filter_words.lines().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if let Ok(re) = Regex::new(line) {
                if re.is_match(text) {
                    return true;
                }
            } else if text.contains(line) {
                return true;
            }
        }
        false
    }

    pub async fn broadcast_notification(
        &self,
        cfg: &AppConfig,
        proxy_client: &Client,
        category: &str, // "realtime_strm" | "sync_task" | "circuit_breaker" | "emby_event" | "test"
        title: &str,
        content: &str,
    ) -> Vec<String> {
        let full_text = format!("{}\n{}", title, content);

        // 1. Telegram
        let tg = &cfg.telegram;
        let tg_want = category == "test"
            || (tg.enabled
                && match category {
                    "realtime_strm" => tg.notify_realtime_strm,
                    "sync_task" => tg.notify_sync_task,
                    "circuit_breaker" => tg.notify_circuit_breaker,
                    "emby_event" => tg.notify_emby_event,
                    _ => true,
                });
        let tg_eligible = tg_want
            && !tg.bot_token.trim().is_empty()
            && !tg.chat_id.trim().is_empty()
            && (category == "test" || !Self::hit_filter_words(&full_text, &tg.filter_words));

        // 2. WeChat (企业微信)
        let wc = &cfg.wechat;
        let wc_want = category == "test"
            || (wc.enabled
                && match category {
                    "realtime_strm" => wc.notify_realtime_strm,
                    "sync_task" => wc.notify_sync_task,
                    "circuit_breaker" => wc.notify_circuit_breaker,
                    "emby_event" => wc.notify_emby_event,
                    _ => true,
                });
        let wc_eligible =
            wc_want && (category == "test" || !Self::hit_filter_words(&full_text, &wc.filter_words));

        // 3. Custom Message Webhook
        let cm = &cfg.custom_notify;
        let cm_eligible = (category == "test" || cm.enabled) && !cm.url.trim().is_empty();

        let tg_fut = async {
            if tg_eligible {
                let cli = if tg.use_google_proxy {
                    proxy_client
                } else {
                    &self.lan_client
                };
                Some(match self.send_telegram(cli, tg, &full_text).await {
                    Ok(m) => m,
                    Err(e) => format!("Telegram 发送失败: {}", e),
                })
            } else {
                None
            }
        };

        let wc_fut = async {
            if wc_eligible {
                Some(match self.send_wechat(wc, &full_text).await {
                    Ok(m) => m,
                    Err(e) => format!("企业微信发送失败: {}", e),
                })
            } else {
                None
            }
        };

        let cm_fut = async {
            if cm_eligible {
                Some(match self.send_custom_notify(cm, title, content).await {
                    Ok(m) => m,
                    Err(e) => format!("自定义通知发送失败: {}", e),
                })
            } else {
                None
            }
        };

        let (tg_res, wc_res, cm_res) = tokio::join!(tg_fut, wc_fut, cm_fut);

        let mut results = Vec::new();
        if let Some(m) = tg_res {
            results.push(m);
        }
        if let Some(m) = wc_res {
            results.push(m);
        }
        if let Some(m) = cm_res {
            results.push(m);
        }
        results
    }

    pub async fn send_telegram(
        &self,
        client: &Client,
        tg: &TelegramChannelConfig,
        text: &str,
    ) -> Result<String> {
        #[cfg(test)]
        let api_base = self
            .telegram_api_base
            .as_deref()
            .unwrap_or("https://api.telegram.org")
            .trim_end_matches('/');
        #[cfg(not(test))]
        let api_base = "https://api.telegram.org";

        let url = format!("{}/bot{}/sendMessage", api_base, tg.bot_token.trim());
        let resp = client
            .post(&url)
            .timeout(Duration::from_secs(20))
            .json(&json!({
                "chat_id": tg.chat_id.trim(),
                "text": text,
                "disable_web_page_preview": true
            }))
            .send()
            .await
            .map_err(|e| anyhow!("Telegram 请求失败: {}", e.without_url()))?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            tracing::warn!(
                status = status.as_u16(),
                body_snippet = %truncate_body_for_log(&body, 256),
                "Telegram notification returned non-success status"
            );
            bail!("Telegram 返回 HTTP {}", status);
        }
        Ok("Telegram 消息推送成功".to_string())
    }

    fn get_wechat_token_lock(&self, key: &WeChatTokenKey) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.wechat_token_locks.lock();
        if locks.len() >= Self::WECHAT_TOKEN_CACHE_MAX_ENTRIES {
            locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        Arc::clone(
            locks
                .entry(key.clone())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }

    fn read_cached_wechat_token(
        &self,
        key: &WeChatTokenKey,
        failed_token: Option<&str>,
    ) -> Option<String> {
        let now = Instant::now();
        let guard = self.wechat_token_cache.read();
        guard.get(key).and_then(|entry| {
            if now < entry.expires_at
                && failed_token.map_or(true, |failed| entry.access_token != failed)
            {
                Some(entry.access_token.clone())
            } else {
                None
            }
        })
    }

    fn invalidate_wechat_token(
        &self,
        proxy: &str,
        corpid: &str,
        appsecret: &str,
        failed_token: &str,
    ) {
        let key = WeChatTokenKey {
            proxy: proxy.to_string(),
            corpid: corpid.to_string(),
            appsecret: appsecret.to_string(),
        };
        let mut guard = self.wechat_token_cache.write();
        if guard
            .get(&key)
            .is_some_and(|entry| entry.access_token == failed_token)
        {
            guard.remove(&key);
        }
    }

    async fn get_wechat_access_token(
        &self,
        proxy: &str,
        corpid: &str,
        appsecret: &str,
        failed_token: Option<&str>,
    ) -> Result<String> {
        let key = WeChatTokenKey {
            proxy: proxy.to_string(),
            corpid: corpid.to_string(),
            appsecret: appsecret.to_string(),
        };

        let tok_url = format!("{}/cgi-bin/gettoken", proxy);
        self.validate_outbound_url(&tok_url)?;

        if let Some(token) = self.read_cached_wechat_token(&key, failed_token) {
            return Ok(token);
        }

        let key_lock = self.get_wechat_token_lock(&key);
        let _flight_guard = key_lock.lock().await;

        if let Some(token) = self.read_cached_wechat_token(&key, failed_token) {
            return Ok(token);
        }

        let tok_resp = self
            .lan_client
            .get(&tok_url)
            .query(&[("corpid", corpid), ("corpsecret", appsecret)])
            .send()
            .await
            .map_err(|e| anyhow!("获取企微 access_token 请求失败: {}", e.without_url()))?;
        let tok_status = tok_resp.status();
        let tok_body = tok_resp.text().await.unwrap_or_default();
        if !tok_status.is_success() {
            tracing::warn!(
                status = tok_status.as_u16(),
                body_snippet = %truncate_body_for_log(&tok_body, 256),
                "WeChat gettoken returned non-success status"
            );
            bail!("获取企微 access_token 失败 (HTTP {})", tok_status);
        }
        let tok_val: serde_json::Value = serde_json::from_str(&tok_body).map_err(|_| {
            tracing::warn!(
                status = tok_status.as_u16(),
                body_snippet = %truncate_body_for_log(&tok_body, 256),
                "WeChat gettoken returned non-JSON response"
            );
            anyhow!("获取企微 access_token 失败 (HTTP {})", tok_status)
        })?;
        let tok_errcode = tok_val.get("errcode").and_then(|v| v.as_i64());
        let access_token = tok_val
            .get("access_token")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                tracing::warn!(
                    status = tok_status.as_u16(),
                    errcode = ?tok_errcode,
                    body_snippet = %truncate_body_for_log(&tok_body, 256),
                    "WeChat gettoken response missing access_token"
                );
                match tok_errcode {
                    Some(code) => anyhow!(
                        "获取企微 access_token 失败 (HTTP {}, errcode {})",
                        tok_status,
                        code
                    ),
                    None => anyhow!("获取企微 access_token 失败 (HTTP {})", tok_status),
                }
            })?
            .to_string();

        let expires_in_secs = tok_val
            .get("expires_in")
            .and_then(|v| v.as_u64())
            .unwrap_or(Self::WECHAT_TOKEN_DEFAULT_EXPIRES_IN_SECS);
        let effective_ttl = expires_in_secs.saturating_sub(Self::WECHAT_TOKEN_REFRESH_MARGIN_SECS);
        if effective_ttl > 0 {
            let now = Instant::now();
            let expires_at = now + Duration::from_secs(effective_ttl);
            let mut guard = self.wechat_token_cache.write();
            guard.retain(|_, entry| now < entry.expires_at);
            while !guard.contains_key(&key) && guard.len() >= Self::WECHAT_TOKEN_CACHE_MAX_ENTRIES {
                if let Some(oldest_key) = guard
                    .iter()
                    .min_by_key(|(_, entry)| entry.expires_at)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest_key);
                } else {
                    break;
                }
            }
            guard.insert(
                key,
                CachedWeChatToken {
                    access_token: access_token.clone(),
                    expires_at,
                },
            );
        }

        Ok(access_token)
    }

    pub async fn send_wechat(&self, wc: &WeChatChannelConfig, text: &str) -> Result<String> {
        let proxy = if wc.proxy_url.trim().is_empty() {
            "https://qyapi.weixin.qq.com"
        } else {
            wc.proxy_url.trim().trim_end_matches('/')
        };
        if wc.mode == "webhook_bot" {
            if wc.bot_webhook_key.trim().is_empty() {
                bail!("未填写企业微信群机器人 Webhook Key");
            }
            let url = format!("{}/cgi-bin/webhook/send", proxy);
            self.validate_outbound_url(&url)?;
            let r = self
                .lan_client
                .post(&url)
                .query(&[("key", wc.bot_webhook_key.trim())])
                .json(&json!({
                    "msgtype": "text",
                    "text": { "content": text }
                }))
                .send()
                .await
                .map_err(|e| anyhow!("企微机器人请求失败: {}", e.without_url()))?;
            let status = r.status();
            let body = r.text().await.unwrap_or_default();
            if !status.is_success() {
                tracing::warn!(
                    status = status.as_u16(),
                    body_snippet = %truncate_body_for_log(&body, 256),
                    "WeChat webhook_bot returned non-success status"
                );
                bail!("企微机器人返回 HTTP {}", status);
            }
            let val: serde_json::Value = serde_json::from_str(&body).map_err(|_| {
                tracing::warn!(
                    status = status.as_u16(),
                    body_snippet = %truncate_body_for_log(&body, 256),
                    "WeChat webhook_bot returned non-JSON response"
                );
                anyhow!("企微机器人返回无效响应 (HTTP {})", status)
            })?;
            let errcode = val.get("errcode").and_then(|v| v.as_i64()).unwrap_or(-1);
            if errcode != 0 {
                tracing::warn!(
                    status = status.as_u16(),
                    errcode = errcode,
                    body_snippet = %truncate_body_for_log(&body, 256),
                    "WeChat webhook_bot returned error payload"
                );
                bail!("企微机器人返回错误 (HTTP {}, errcode {})", status, errcode);
            }
            return Ok("企业微信群机器人推送成功".to_string());
        }

        let corpid = wc.corpid.trim();
        let appsecret = wc.appsecret.trim();
        if corpid.is_empty() || appsecret.is_empty() {
            bail!("未完整填写企业微信 CorpID 与 AppSecret");
        }
        let agent_id: i64 = wc.agentid.trim().parse().unwrap_or(1000002);
        let touser = if wc.touser.trim().is_empty() {
            "@all"
        } else {
            wc.touser.trim()
        };
        let send_url = format!("{}/cgi-bin/message/send", proxy);
        self.validate_outbound_url(&send_url)?;

        let mut access_token = self
            .get_wechat_access_token(proxy, corpid, appsecret, None)
            .await?;

        for attempt in 0..2 {
            let send_resp = self
                .lan_client
                .post(&send_url)
                .query(&[("access_token", access_token.as_str())])
                .json(&json!({
                    "touser": touser,
                    "msgtype": "text",
                    "agentid": agent_id,
                    "text": { "content": text }
                }))
                .send()
                .await
                .map_err(|e| anyhow!("企微消息请求失败: {}", e.without_url()))?;
            let send_status = send_resp.status();
            let send_body = send_resp.text().await.unwrap_or_default();
            if !send_status.is_success() {
                tracing::warn!(
                    status = send_status.as_u16(),
                    body_snippet = %truncate_body_for_log(&send_body, 256),
                    "WeChat message/send returned non-success status"
                );
                bail!("企微发送失败 (HTTP {})", send_status);
            }
            let send_val: serde_json::Value = serde_json::from_str(&send_body).map_err(|_| {
                tracing::warn!(
                    status = send_status.as_u16(),
                    body_snippet = %truncate_body_for_log(&send_body, 256),
                    "WeChat message/send returned non-JSON response"
                );
                anyhow!("企微发送失败 (HTTP {})", send_status)
            })?;
            let errcode = send_val
                .get("errcode")
                .and_then(|v| v.as_i64())
                .unwrap_or(-1);
            if errcode == 0 {
                return Ok("企业微信应用消息推送成功".to_string());
            }
            if matches!(errcode, 40001 | 40014 | 42001) {
                self.invalidate_wechat_token(proxy, corpid, appsecret, &access_token);
                if attempt == 0 {
                    access_token = self
                        .get_wechat_access_token(proxy, corpid, appsecret, Some(&access_token))
                        .await?;
                    continue;
                }
            }
            tracing::warn!(
                status = send_status.as_u16(),
                errcode = errcode,
                body_snippet = %truncate_body_for_log(&send_body, 256),
                "WeChat message/send returned error payload"
            );
            bail!("企微发送失败 (HTTP {}, errcode {})", send_status, errcode);
        }

        unreachable!("WeChat send retry loop always returns on attempt 0 or 1")
    }

    pub async fn send_custom_notify(
        &self,
        cm: &CustomMessageNotifyConfig,
        title: &str,
        content: &str,
    ) -> Result<String> {
        if cm.url.trim().is_empty() {
            bail!("未填写自定义通知 URL");
        }
        let escaped_url = cm
            .url
            .trim()
            .replace("{{title}}", &url::form_urlencoded::byte_serialize(title.as_bytes()).collect::<String>())
            .replace("{{content}}", &url::form_urlencoded::byte_serialize(content.as_bytes()).collect::<String>());
        self.validate_outbound_url(&escaped_url)?;

        let mut req = if cm.method.eq_ignore_ascii_case("GET") {
            self.lan_client.get(&escaped_url)
        } else {
            let body = cm
                .body_template
                .replace("{{title}}", &title.replace('"', "\\\""))
                .replace("{{content}}", &content.replace('\n', "\\n").replace('"', "\\\""));
            self.lan_client
                .post(&escaped_url)
                .header("Content-Type", "application/json")
                .body(body)
        };
        for (k, v) in &cm.headers {
            if !k.trim().is_empty() {
                req = req.header(k.trim(), v.trim());
            }
        }
        let r = req.timeout(Duration::from_secs(15)).send().await?;
        let status = r.status();
        if !status.is_success() {
            let body = r.text().await.unwrap_or_default();
            tracing::warn!(
                channel_name = %cm.name,
                status = status.as_u16(),
                body_snippet = %truncate_body_for_log(&body, 256),
                "Custom notify returned non-success status"
            );
            bail!("HTTP {}", status);
        }
        Ok(format!("{} 推送成功", cm.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_plan_rclone_refreshes_folder_move_does_not_recurse_library_root() {
        let shared = vec![RegexMappingRule {
            regex: "^/pilipili2/(.*)$".into(),
            replacement: "/$1".into(),
        }];
        let target = RcloneTarget {
            id: "rc1".into(),
            name: "r1".into(),
            enabled: true,
            host: "http://127.0.0.1:5572".into(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 30,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        };
        let hints = vec![
            RcloneRefreshHint {
                path: "/pilipili2/Aniup/Show (2026)".into(),
                is_dir: true,
                is_deleted: true,
            },
            RcloneRefreshHint {
                path: "/pilipili2/Anime/Show (2026)".into(),
                is_dir: true,
                is_deleted: false,
            },
            RcloneRefreshHint {
                path: "/pilipili2/Anime/Show (2026)/Season 1/E01.mkv".into(),
                is_dir: false,
                is_deleted: false,
            },
        ];

        let plan = IntegrationDispatcher::plan_rclone_refreshes(&shared, &target, &hints);
        assert_eq!(
            plan,
            vec![
                ("Anime".to_string(), false),
                ("Anime/Show (2026)".to_string(), true),
                ("Aniup".to_string(), false),
            ]
        );
    }

    #[test]
    fn test_optimize_downstream_events_folder_move_prunes_children_and_metadata() {
        let protected = vec![
            "/Media/strm/Aniup".to_string(),
            "/Media/strm/Anime".to_string(),
        ];
        let mut events = vec![
            DownstreamChangeEvent {
                action: "delete".into(),
                media_kind: "folder".into(),
                is_dir: true,
                cloud_rel_path: "/pilipili2/Aniup/Show (2026)".into(),
                local_path: "/Media/strm/Aniup/Show (2026)".into(),
                file_size: 0,
            },
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "folder".into(),
                is_dir: true,
                cloud_rel_path: "/pilipili2/Anime/Show (2026)".into(),
                local_path: "/Media/strm/Anime/Show (2026)".into(),
                file_size: 0,
            },
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "metadata".into(),
                is_dir: false,
                cloud_rel_path: "/pilipili2/Anime/Show (2026)/poster.jpg".into(),
                local_path: "/Media/strm/Anime/Show (2026)/poster.jpg".into(),
                file_size: 1024,
            },
        ];
        for i in 1..=84 {
            events.push(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: format!("/pilipili2/Anime/Show (2026)/Season 1/E{:02}.mkv", i),
                local_path: format!("/Media/strm/Anime/Show (2026)/Season 1/E{:02}.strm", i),
                file_size: 1000,
            });
        }

        let opt = optimize_downstream_events(&events, &protected);
        assert_eq!(opt.len(), 2);
        assert_eq!(opt[0].action, "delete");
        assert!(opt[0].is_dir);
        assert_eq!(opt[0].local_path, "/Media/strm/Aniup/Show (2026)");
        assert_eq!(opt[1].action, "create");
        assert!(opt[1].is_dir);
        assert_eq!(opt[1].local_path, "/Media/strm/Anime/Show (2026)");
    }

    #[test]
    fn test_optimize_downstream_events_bulk_rename_collapses_creates_never_deletes() {
        let protected = vec![
            "/Media/strm/Anime".to_string(),
            "/pilipili2/Anime".to_string(),
        ];
        let mut events = Vec::new();
        for i in 1..=12 {
            events.push(DownstreamChangeEvent {
                action: "delete".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: format!("/pilipili2/Anime/Show/Season 1/E{:02}_old.mkv", i),
                local_path: format!("/Media/strm/Anime/Show/Season 1/E{:02}_old.strm", i),
                file_size: 0,
            });
            events.push(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: format!("/pilipili2/Anime/Show/Season 1/E{:02}_new.mkv", i),
                local_path: format!("/Media/strm/Anime/Show/Season 1/E{:02}_new.strm", i),
                file_size: 1000,
            });
        }
        // Sibling metadata in same dir should be suppressed; standalone metadata in another dir kept
        events.push(DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "metadata".into(),
            is_dir: false,
            cloud_rel_path: "/pilipili2/Anime/Show/Season 1/season.nfo".into(),
            local_path: "/Media/strm/Anime/Show/Season 1/season.nfo".into(),
            file_size: 200,
        });
        events.push(DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "metadata".into(),
            is_dir: false,
            cloud_rel_path: "/pilipili2/Anime/OtherShow/poster.jpg".into(),
            local_path: "/Media/strm/Anime/OtherShow/poster.jpg".into(),
            file_size: 500,
        });

        let opt = optimize_downstream_events(&events, &protected);
        // 12 individual deletes + 1 collapsed Season 1 create + 1 standalone OtherShow poster.jpg = 14
        assert_eq!(opt.len(), 14);
        assert_eq!(opt.iter().filter(|e| e.action == "delete" && !e.is_dir).count(), 12);
        assert!(opt
            .iter()
            .any(|e| e.action == "create" && e.is_dir && e.local_path == "/Media/strm/Anime/Show/Season 1"));
        assert!(opt
            .iter()
            .any(|e| e.media_kind == "metadata" && e.local_path == "/Media/strm/Anime/OtherShow/poster.jpg"));
    }

    #[test]
    fn test_optimize_downstream_events_never_collapses_protected_library_root() {
        let protected = vec![
            "/Media/strm/Movies".to_string(),
            "/pilipili2/Movies".to_string(),
        ];
        let events: Vec<_> = (1..=4)
            .map(|i| DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: format!("/pilipili2/Movies/Movie{}.mkv", i),
                local_path: format!("/Media/strm/Movies/Movie{}.strm", i),
                file_size: 1000,
            })
            .collect();

        let opt = optimize_downstream_events(&events, &protected);
        assert_eq!(opt.len(), 4);
        assert!(opt.iter().all(|e| !e.is_dir));
    }

    #[test]
    fn test_optimize_deep_refresh_paths_and_cd2_compat_payload() {
        let protected = vec!["/Media/strm/Anime".to_string()];
        let paths: HashSet<String> = (1..=4)
            .map(|i| format!("/Media/strm/Anime/Show/Season 1/E{:02}.strm", i))
            .collect();
        let deep = optimize_deep_refresh_paths(&paths, &protected);
        assert_eq!(deep, vec!["/Media/strm/Anime/Show/Season 1".to_string()]);

        let evs = vec![DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: "/Anime/Show (2026)".into(),
            local_path: "/Media/strm/Anime/Show (2026)".into(),
            file_size: 0,
        }];
        let payload = IntegrationDispatcher::build_clouddrive2_compat_payload(&evs).unwrap();
        assert_eq!(payload["data"][0]["is_dir"], serde_json::json!(true));
        assert!(payload["event_time"].as_str().unwrap_or("").len() >= 10);
        assert!(payload["send_time"].as_str().unwrap_or("").len() >= 10);
    }

    #[test]
    fn test_rclone_and_alist_mapping_match_shallow_root_guard_and_cap() {
        let shared = vec![RegexMappingRule {
            regex: "^/gdshare0301/EMBY/(.*)$".into(),
            replacement: "/$1".into(),
        }];
        let rc = RcloneTarget {
            id: "rc1".into(),
            name: "r1".into(),
            enabled: true,
            host: "http://127.0.0.1:5572".into(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 30,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        };
        let hints = vec![
            // Foreign drive path should be ignored because mapping did not match
            RcloneRefreshHint {
                path: "/other_drive/Movie/Ignored.mkv".into(),
                is_dir: false,
                is_deleted: false,
            },
            // Shallow top-level library root directory must stay non-recursive
            RcloneRefreshHint {
                path: "/gdshare0301/EMBY/Anime".into(),
                is_dir: true,
                is_deleted: false,
            },
            // Deep show directory still refreshes recursively
            RcloneRefreshHint {
                path: "/gdshare0301/EMBY/Movie/Demo (2026)".into(),
                is_dir: true,
                is_deleted: false,
            },
        ];
        let plan = IntegrationDispatcher::plan_rclone_refreshes(&shared, &rc, &hints);
        assert!(!plan.iter().any(|(d, _)| d.contains("other_drive")));
        assert!(plan.contains(&("Anime".to_string(), false)));
        assert!(plan.contains(&("Movie/Demo (2026)".to_string(), true)));

        // Cap check: 80 scattered dirs must be capped to <= MAX_RCLONE_REFRESH_DIRS
        let storm_hints: Vec<_> = (0..80)
            .map(|i| RcloneRefreshHint {
                path: format!("/gdshare0301/EMBY/Group{}/Show{}/E01.mkv", i / 2, i),
                is_dir: false,
                is_deleted: false,
            })
            .collect();
        let storm_plan = IntegrationDispatcher::plan_rclone_refreshes(&shared, &rc, &storm_hints);
        assert!(storm_plan.len() <= IntegrationDispatcher::MAX_RCLONE_REFRESH_DIRS);

        // Alist skips unmatched paths and refreshes both parent + self for directory changes
        let alist = AlistTarget {
            id: "a1".into(),
            name: "alist".into(),
            enabled: true,
            host: "http://127.0.0.1:5244".into(),
            token: String::new(),
            timeout_seconds: 30,
            regex_mappings: vec![RegexMappingRule {
                regex: "^/gdshare0301/EMBY/(.*)$".into(),
                replacement: "/gd/$1".into(),
            }],
            mappings: vec![],
        };
        let alist_dirs = IntegrationDispatcher::plan_alist_refreshes(
            &alist,
            &[
                ("/other_drive/Anime/Skip.mkv".into(), false),
                ("/gdshare0301/EMBY/Anime/Show (2026)".into(), true),
            ],
        );
        assert_eq!(
            alist_dirs,
            vec![
                "/gd/Anime".to_string(),
                "/gd/Anime/Show (2026)".to_string()
            ]
        );
    }

    #[tokio::test]
    async fn test_check_mount_rule_local_sign_file_exists_missing_and_timeout() {
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let sign_path = tmp.path().join(".mount_ok");
        std::fs::write(&sign_path, b"ok").unwrap();

        let ok_rule = CloudStatusRule {
            id: "r1".into(),
            name: "LocalMount".into(),
            enabled: true,
            sign_file: sign_path.to_string_lossy().to_string(),
            sign_file_url: String::new(),
        };
        let ok_msg = dispatcher.check_mount_rule(&ok_rule).await.unwrap();
        assert!(ok_msg.contains("本地标志文件正常"));

        let missing_rule = CloudStatusRule {
            id: "r2".into(),
            name: "MissingMount".into(),
            enabled: true,
            sign_file: tmp.path().join("does_not_exist").to_string_lossy().to_string(),
            sign_file_url: String::new(),
        };
        let missing_err = dispatcher.check_mount_rule(&missing_rule).await.unwrap_err();
        assert!(missing_err.to_string().contains("不存在"));

        // Verify a stalled blocking probe times out cleanly without blocking concurrent Tokio tasks
        let concurrent_ticks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ticks_bg = concurrent_ticks.clone();
        let ticker = tokio::spawn(async move {
            for _ in 0..5 {
                tokio::time::sleep(Duration::from_millis(10)).await;
                ticks_bg.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        });

        let started = std::time::Instant::now();
        let timeout_err = dispatcher
            .probe_local_with_timeout("/mnt/stalled_fuse/.sign", Duration::from_millis(80), || {
                std::thread::sleep(Duration::from_millis(300));
                true
            })
            .await
            .unwrap_err();
        let elapsed = started.elapsed();
        ticker.await.unwrap();

        assert!(timeout_err.to_string().contains("超时"));
        assert!(elapsed < Duration::from_millis(250));
        assert!(concurrent_ticks.load(std::sync::atomic::Ordering::Relaxed) >= 3);
    }

    #[tokio::test]
    async fn test_probe_local_with_timeout_deduplicates_in_flight_per_sign_file() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let sign_file = "/mnt/fuse_dedupe/.sign";
        let calls = Arc::new(AtomicUsize::new(0));
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = Arc::new(std::sync::Mutex::new(release_rx));

        let c1 = Arc::clone(&calls);
        let r1 = Arc::clone(&release_rx);
        let d1 = dispatcher.clone();
        let first = tokio::spawn(async move {
            d1.probe_local_with_timeout(sign_file, Duration::from_millis(60), move || {
                c1.fetch_add(1, Ordering::SeqCst);
                let _ = r1.lock().unwrap().recv_timeout(Duration::from_secs(2));
                true
            })
            .await
        });

        // Give the first probe a moment to register in-flight
        tokio::time::sleep(Duration::from_millis(15)).await;

        // Second probe while first is still in flight must coalesce (no extra spawn_blocking)
        let c2 = Arc::clone(&calls);
        let second_err = dispatcher
            .probe_local_with_timeout(sign_file, Duration::from_millis(60), move || {
                c2.fetch_add(1, Ordering::SeqCst);
                true
            })
            .await
            .unwrap_err();
        assert!(second_err.to_string().contains("超时"));

        let first_err = first.await.unwrap().unwrap_err();
        assert!(first_err.to_string().contains("超时"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Even after both timed out, a third probe while the blocking call is still stuck must still coalesce
        let c3 = Arc::clone(&calls);
        let d3 = dispatcher.clone();
        let third = tokio::spawn(async move {
            d3.probe_local_with_timeout(sign_file, Duration::from_secs(2), move || {
                c3.fetch_add(1, Ordering::SeqCst);
                false
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(15)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Unblock the single in-flight probe; the waiting third caller should receive its result
        let _ = release_tx.send(());
        let third_res = third.await.unwrap().unwrap();
        assert!(third_res.contains("本地标志文件正常"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Once finished, a new probe for the same sign_file executes freshly
        let c4 = Arc::clone(&calls);
        let fourth_res = dispatcher
            .probe_local_with_timeout(sign_file, Duration::from_secs(1), move || {
                c4.fetch_add(1, Ordering::SeqCst);
                true
            })
            .await
            .unwrap();
        assert!(fourth_res.contains("本地标志文件正常"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn test_ssrf_loopback_and_metadata_blocked_before_connecting() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();

        let server = tokio::spawn(async move {
            loop {
                if let Ok((mut sock, _)) = listener.accept().await {
                    hits_clone.fetch_add(1, Ordering::SeqCst);
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK")
                        .await;
                }
            }
        });

        let strict_dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();
        let default_dispatcher = IntegrationDispatcher::new().unwrap();
        let loopback_base = format!("http://127.0.0.1:{}", addr.port());
        let metadata_base = "http://169.254.169.254";
        let gcp_metadata_base = "http://metadata.google.internal";

        // Default self-hosted dispatcher unconditionally blocks cloud metadata targets
        for base in [metadata_base, gcp_metadata_base] {
            let rclone = RcloneTarget {
                id: "rc".into(),
                name: "rc".into(),
                enabled: true,
                host: base.into(),
                endpoint: "/vfs/refresh".into(),
                username: String::new(),
                password: String::new(),
                clear_password: false,
                timeout_seconds: 5,
                wait_sync: false,
                regex_mappings: vec![],
                mappings: vec![],
            };
            assert!(default_dispatcher
                .test_or_full_refresh_rclone(&rclone, false)
                .await
                .is_err());
        }

        // Strict dispatcher blocks loopback and metadata across all outbound integration paths
        for base in [loopback_base.as_str(), metadata_base] {
            let rclone = RcloneTarget {
                id: "rc".into(),
                name: "rc".into(),
                enabled: true,
                host: base.into(),
                endpoint: "/vfs/refresh".into(),
                username: String::new(),
                password: String::new(),
                clear_password: false,
                timeout_seconds: 5,
                wait_sync: false,
                regex_mappings: vec![],
                mappings: vec![],
            };
            assert!(strict_dispatcher
                .test_or_full_refresh_rclone(&rclone, false)
                .await
                .is_err());

            let alist = AlistTarget {
                id: "al".into(),
                name: "al".into(),
                enabled: true,
                host: base.into(),
                token: String::new(),
                timeout_seconds: 5,
                regex_mappings: vec![],
                mappings: vec![],
            };
            assert!(strict_dispatcher.test_alist(&alist).await.is_err());

            let emby = EmbyServerConfig {
                id: "em".into(),
                name: "em".into(),
                enabled: true,
                host: base.into(),
                public_host: String::new(),
                api_key: "dummy-key".into(),
                time_delay: 0,
                refresh_on_strm: true,
                refresh_on_metadata: true,
                refresh_on_wash: true,
                path_mappings: vec![],
            };
            assert!(strict_dispatcher.test_emby_server(&emby).await.is_err());

            let wc_bot = WeChatChannelConfig {
                enabled: true,
                mode: "webhook_bot".into(),
                proxy_url: base.into(),
                bot_webhook_key: "key".into(),
                ..Default::default()
            };
            assert!(strict_dispatcher.send_wechat(&wc_bot, "hello").await.is_err());

            let wc_app = WeChatChannelConfig {
                enabled: true,
                mode: "app".into(),
                proxy_url: base.into(),
                corpid: "corp".into(),
                appsecret: "sec".into(),
                agentid: "1000002".into(),
                ..Default::default()
            };
            assert!(strict_dispatcher.send_wechat(&wc_app, "hello").await.is_err());

            let custom = CustomMessageNotifyConfig {
                enabled: true,
                name: "custom".into(),
                url: format!("{}/notify", base),
                method: "POST".into(),
                body_template: r#"{"t":"{{title}}"}"#.into(),
                headers: HashMap::new(),
            };
            assert!(strict_dispatcher
                .send_custom_notify(&custom, "title", "body")
                .await
                .is_err());

            let hook = OutboundWebhookConfig {
                id: "h1".into(),
                name: "hook".into(),
                enabled: true,
                url: format!("{}/hook", base),
                format: WebhookFormat::NativeJson,
                custom_body_template: String::new(),
                secret: String::new(),
                clear_secret: false,
                headers: HashMap::new(),
                path_mappings: vec![],
                regex_mappings: vec![],
                notify_unmatched: true,
                expand_folder_delete: false,
                timeout_seconds: 5,
            };
            let ev = DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/Movies/a.mkv".into(),
                local_path: "/strm/Movies/a.strm".into(),
                file_size: 100,
            };
            let logs = strict_dispatcher
                .notify_outbound_webhooks(&[hook], "t", "d", &[ev], &[])
                .await;
            assert_eq!(logs.len(), 1);
            assert!(logs[0].contains("URL 校验失败"));
        }

        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "local listener must receive zero connections when SSRF URLs are rejected"
        );
        server.abort();
    }

    #[tokio::test]
    async fn test_redirect_validates_every_hop_allows_safe_redirects_and_blocks_disallowed_or_excessive_hops() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        // 1. Safe destination server (e.g. reverse-proxied media server)
        let ok_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ok_addr = ok_listener.local_addr().unwrap();
        let ok_hits = Arc::new(AtomicUsize::new(0));
        let ok_hits_clone = ok_hits.clone();
        let ok_server = tokio::spawn(async move {
            loop {
                if let Ok((mut sock, _)) = ok_listener.accept().await {
                    ok_hits_clone.fetch_add(1, Ordering::SeqCst);
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK")
                        .await;
                }
            }
        });

        // 2. Redirector server handling /safe (308 -> ok_server), /ssrf (302 -> metadata), /loop (302 -> /loop)
        let redirect_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redirect_addr = redirect_listener.local_addr().unwrap();
        let safe_location = format!("http://127.0.0.1:{}/final", ok_addr.port());
        let loop_location = format!("http://127.0.0.1:{}/loop", redirect_addr.port());
        let redirect_server = tokio::spawn(async move {
            loop {
                if let Ok((mut sock, _)) = redirect_listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let resp = if req.contains("GET /safe") || req.contains("POST /safe") {
                        format!(
                            "HTTP/1.1 308 Permanent Redirect\r\nLocation: {}\r\nContent-Length: 0\r\n\r\n",
                            safe_location
                        )
                    } else if req.contains("/ssrf") {
                        "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\n\r\n"
                            .to_string()
                    } else {
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\n\r\n",
                            loop_location
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            }
        });

        // Default self-hosted dispatcher follows safe 308 redirect to local server
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let base = format!("http://127.0.0.1:{}", redirect_addr.port());

        let safe_custom = CustomMessageNotifyConfig {
            enabled: true,
            name: "safe".into(),
            url: format!("{}/safe", base),
            method: "GET".into(),
            body_template: String::new(),
            headers: HashMap::new(),
        };
        assert!(dispatcher
            .send_custom_notify(&safe_custom, "t", "b")
            .await
            .is_ok());
        assert_eq!(ok_hits.load(Ordering::SeqCst), 1);

        // Redirect to cloud metadata (169.254.169.254) is denied by custom redirect policy
        let ssrf_custom = CustomMessageNotifyConfig {
            enabled: true,
            name: "ssrf".into(),
            url: format!("{}/ssrf", base),
            method: "GET".into(),
            body_template: String::new(),
            headers: HashMap::new(),
        };
        let ssrf_err = dispatcher
            .send_custom_notify(&ssrf_custom, "t", "b")
            .await
            .unwrap_err();
        assert!(
            ssrf_err.to_string().contains("disallowed") || ssrf_err.to_string().contains("redirect"),
            "unexpected ssrf redirect error: {}",
            ssrf_err
        );

        // Excessive redirects (> 5 hops) are rejected
        let loop_custom = CustomMessageNotifyConfig {
            enabled: true,
            name: "loop".into(),
            url: format!("{}/loop", base),
            method: "GET".into(),
            body_template: String::new(),
            headers: HashMap::new(),
        };
        let loop_err = dispatcher
            .send_custom_notify(&loop_custom, "t", "b")
            .await
            .unwrap_err();
        assert!(
            loop_err.to_string().contains("maximum redirect hops")
                || loop_err.to_string().contains("redirect"),
            "unexpected loop redirect error: {}",
            loop_err
        );

        redirect_server.abort();
        ok_server.abort();
    }

    #[tokio::test]
    async fn test_upstream_error_bodies_are_not_reflected_to_callers() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let err_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let err_addr = err_listener.local_addr().unwrap();
        let err_server = tokio::spawn(async move {
            loop {
                if let Ok((mut sock, _)) = err_listener.accept().await {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req_line = String::from_utf8_lossy(&buf[..n]);
                    let resp = if req_line.contains("/cgi-bin/webhook/send") {
                        let body = r#"{"errcode":40001,"errmsg":"SENSITIVE_WECHAT_BOT_SECRET"}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else if req_line.contains("/cgi-bin/gettoken") {
                        let body = r#"{"errcode":40013,"errmsg":"SENSITIVE_WECHAT_TOKEN_SECRET"}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else {
                        let body = "SENSITIVE_UPSTREAM_INTERNAL_BODY_9999";
                        format!(
                            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            }
        });

        // Default self-hosted dispatcher connects to 127.0.0.1 out of the box
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let base = format!("http://127.0.0.1:{}", err_addr.port());

        let rclone = RcloneTarget {
            id: "rc".into(),
            name: "rc".into(),
            enabled: true,
            host: base.clone(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 5,
            wait_sync: false,
            regex_mappings: vec![],
            mappings: vec![],
        };
        let rc_err = dispatcher
            .test_or_full_refresh_rclone(&rclone, false)
            .await
            .unwrap_err()
            .to_string();
        assert!(rc_err.contains("500"));
        assert!(!rc_err.contains("SENSITIVE_UPSTREAM_INTERNAL_BODY_9999"));

        let wc_bot = WeChatChannelConfig {
            enabled: true,
            mode: "webhook_bot".into(),
            proxy_url: base.clone(),
            bot_webhook_key: "key".into(),
            ..Default::default()
        };
        let bot_err = dispatcher
            .send_wechat(&wc_bot, "hi")
            .await
            .unwrap_err()
            .to_string();
        assert!(bot_err.contains("40001"), "expected errcode 40001 in {}", bot_err);
        assert!(!bot_err.contains("SENSITIVE_WECHAT_BOT_SECRET"));

        let wc_app = WeChatChannelConfig {
            enabled: true,
            mode: "app".into(),
            proxy_url: base.clone(),
            corpid: "corp".into(),
            appsecret: "sec".into(),
            agentid: "1000002".into(),
            ..Default::default()
        };
        let app_err = dispatcher
            .send_wechat(&wc_app, "hi")
            .await
            .unwrap_err()
            .to_string();
        assert!(app_err.contains("40013"), "expected errcode 40013 in {}", app_err);
        assert!(!app_err.contains("SENSITIVE_WECHAT_TOKEN_SECRET"));

        let custom = CustomMessageNotifyConfig {
            enabled: true,
            name: "custom".into(),
            url: format!("{}/notify", base),
            method: "POST".into(),
            body_template: r#"{"a":"1"}"#.into(),
            headers: HashMap::new(),
        };
        let custom_err = dispatcher
            .send_custom_notify(&custom, "t", "b")
            .await
            .unwrap_err()
            .to_string();
        assert!(custom_err.contains("500"));
        assert!(!custom_err.contains("SENSITIVE_UPSTREAM_INTERNAL_BODY_9999"));

        err_server.abort();
    }

    #[tokio::test]
    async fn test_lan_client_connect_timeout_fails_fast_on_unreachable_port() {
        let dispatcher = IntegrationDispatcher::new().unwrap();
        // Bind an ephemeral port and immediately drop the listener so TCP connect fails fast.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let unused_port = listener.local_addr().unwrap().port();
        drop(listener);

        let t0 = std::time::Instant::now();
        let res = dispatcher
            .lan_client
            .post(format!("http://127.0.0.1:{}/unreachable", unused_port))
            .send()
            .await;
        assert!(res.is_err(), "request to closed port must fail");
        let err = res.unwrap_err();
        assert!(
            err.is_connect() || err.is_timeout(),
            "expected connect or timeout error, got: {}",
            err
        );
        assert!(
            t0.elapsed() < Duration::from_secs(15),
            "unreachable endpoint must fail fast, took {:?}",
            t0.elapsed()
        );
    }

    #[tokio::test]
    async fn test_notify_emby_changes_dispatches_servers_concurrently() {
        use axum::{routing::post, Router};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        let hits = Arc::new(AtomicUsize::new(0));
        let mut servers = Vec::new();
        let mut handles = Vec::new();

        // Spawn 3 mock Emby servers, each configured with time_delay = 1s.
        // Sequential dispatch would take >= 3.0s; concurrent dispatch should finish in ~1.0s.
        for i in 0..3 {
            let hits_c = hits.clone();
            let app = Router::new().route(
                "/emby/Library/Media/Updated",
                post(move || {
                    let h = hits_c.clone();
                    async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        axum::http::StatusCode::NO_CONTENT
                    }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            handles.push(tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            }));
            servers.push(EmbyServerConfig {
                id: format!("emby_{}", i),
                name: format!("Emby-{}", i),
                enabled: true,
                host: format!("http://{}", addr),
                public_host: String::new(),
                api_key: "test-key".into(),
                refresh_on_strm: true,
                refresh_on_metadata: true,
                refresh_on_wash: true,
                time_delay: 1,
                path_mappings: vec![],
            });
        }

        let events = vec![DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Drive/Movies/Test (2026)/Test.mkv".into(),
            local_path: "/strm/Movies/Test (2026)/Test.strm".into(),
            file_size: 1024,
        }];

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let t0 = std::time::Instant::now();
        let logs = dispatcher
            .notify_emby_changes(&servers, &events, &["/strm/Movies".into()])
            .await;
        let elapsed = t0.elapsed();

        for h in handles {
            h.abort();
        }

        assert_eq!(hits.load(Ordering::SeqCst), 3);
        assert_eq!(logs.len(), 3);
        assert!(
            elapsed < Duration::from_millis(2400),
            "3 Emby servers with 1s delay each should run concurrently (<2.4s), took {:?}",
            elapsed
        );
    }

    #[tokio::test]
    async fn test_notify_outbound_webhooks_dispatches_concurrently_and_preserves_hmac() {
        use axum::{body::Bytes, http::HeaderMap, routing::post, Router};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        let secret = "super-secret-hmac-key";
        let hits = Arc::new(AtomicUsize::new(0));
        let valid_sigs = Arc::new(AtomicUsize::new(0));
        let mut hooks = Vec::new();
        let mut handles = Vec::new();

        // Spawn 3 mock webhook endpoints, each sleeping 300ms per POST.
        // With 3 hooks x 2 CustomTemplate events = 6 POSTs:
        // Sequential would take >= 1800ms; concurrent hooks + concurrent batches should finish in < 900ms.
        for i in 0..3 {
            let hits_c = hits.clone();
            let sigs_c = valid_sigs.clone();
            let app = Router::new().route(
                "/hook",
                post(move |headers: HeaderMap, body: Bytes| {
                    let h = hits_c.clone();
                    let s = sigs_c.clone();
                    async move {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        h.fetch_add(1, Ordering::SeqCst);
                        if let Some(sig_hdr) = headers
                            .get("X-StrmFlow-Signature")
                            .and_then(|v| v.to_str().ok())
                        {
                            let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
                            mac.update(&body);
                            let expected = format!(
                                "sha256={}",
                                mac.finalize()
                                    .into_bytes()
                                    .iter()
                                    .map(|b| format!("{:02x}", b))
                                    .collect::<String>()
                            );
                            if sig_hdr == expected {
                                s.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        axum::http::StatusCode::OK
                    }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            handles.push(tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            }));
            hooks.push(OutboundWebhookConfig {
                id: format!("wh_{}", i),
                name: format!("Hook-{}", i),
                enabled: true,
                url: format!("http://{}/hook", addr),
                format: WebhookFormat::CustomTemplate,
                custom_body_template: String::new(),
                secret: secret.into(),
                clear_secret: false,
                headers: HashMap::new(),
                timeout_seconds: 10,
                notify_unmatched: true,
                expand_folder_delete: false,
                regex_mappings: vec![],
                path_mappings: vec![],
            });
        }

        let events = vec![
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/Drive/Movies/A/A.mkv".into(),
                local_path: "/strm/Movies/A/A.strm".into(),
                file_size: 100,
            },
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/Drive/Movies/B/B.mkv".into(),
                local_path: "/strm/Movies/B/B.strm".into(),
                file_size: 200,
            },
        ];

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let t0 = std::time::Instant::now();
        let logs = dispatcher
            .notify_outbound_webhooks(&hooks, "TaskA", "drv1", &events, &["/strm/Movies".into()])
            .await;
        let elapsed = t0.elapsed();

        for h in handles {
            h.abort();
        }

        assert_eq!(hits.load(Ordering::SeqCst), 6);
        assert_eq!(valid_sigs.load(Ordering::SeqCst), 6);
        assert_eq!(logs.len(), 6);
        assert!(
            elapsed < Duration::from_millis(1200),
            "3 hooks x 2 batches (300ms each) should dispatch concurrently (<1.2s), took {:?}",
            elapsed
        );
    }

    #[test]
    fn test_validate_poster_content_type_allowlist() {
        assert_eq!(
            IntegrationDispatcher::validate_poster_content_type(Some("image/jpeg")).unwrap(),
            "image/jpeg"
        );
        assert_eq!(
            IntegrationDispatcher::validate_poster_content_type(Some("image/png")).unwrap(),
            "image/png"
        );
        assert_eq!(
            IntegrationDispatcher::validate_poster_content_type(Some("image/webp")).unwrap(),
            "image/webp"
        );
        assert_eq!(
            IntegrationDispatcher::validate_poster_content_type(Some("image/gif")).unwrap(),
            "image/gif"
        );
        assert_eq!(
            IntegrationDispatcher::validate_poster_content_type(Some("image/avif")).unwrap(),
            "image/avif"
        );
        assert_eq!(
            IntegrationDispatcher::validate_poster_content_type(Some(
                "IMAGE/JPEG; charset=binary"
            ))
            .unwrap(),
            "image/jpeg"
        );
        assert_eq!(
            IntegrationDispatcher::validate_poster_content_type(Some("  image/png ; foo=bar "))
                .unwrap(),
            "image/png"
        );

        for rejected in [
            None,
            Some(""),
            Some("text/html"),
            Some("text/html; charset=utf-8"),
            Some("image/svg+xml"),
            Some("image/svg+xml; charset=utf-8"),
            Some("application/javascript"),
            Some("application/octet-stream"),
            Some("image/jpeg, text/html"),
        ] {
            assert!(
                IntegrationDispatcher::validate_poster_content_type(rejected).is_err(),
                "expected {:?} to be rejected",
                rejected
            );
        }
    }

    #[tokio::test]
    async fn test_proxy_emby_poster_mime_validation_and_size_caps() {
        use axum::{
            body::Body,
            extract::Path as AxumPath,
            http::{header, StatusCode},
            response::{IntoResponse, Response},
            routing::get,
            Router,
        };
        use std::convert::Infallible;

        async fn stub_poster(AxumPath(item_id): AxumPath<String>) -> Response {
            match item_id.as_str() {
                "jpeg" => (
                    [(header::CONTENT_TYPE, "image/jpeg; charset=binary")],
                    b"jpeg-bytes".to_vec(),
                )
                    .into_response(),
                "png" => ([(header::CONTENT_TYPE, "image/png")], b"png-bytes".to_vec())
                    .into_response(),
                "webp" => (
                    [(header::CONTENT_TYPE, "image/webp")],
                    b"webp-bytes".to_vec(),
                )
                    .into_response(),
                "gif" => ([(header::CONTENT_TYPE, "image/gif")], b"gif-bytes".to_vec())
                    .into_response(),
                "avif" => ([(header::CONTENT_TYPE, "image/avif")], b"avif-bytes".to_vec())
                    .into_response(),
                "html" => (
                    [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                    r#"<div data-marker="inert">canary</div>"#,
                )
                    .into_response(),
                "svg" => (
                    [(header::CONTENT_TYPE, "image/svg+xml")],
                    "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
                )
                    .into_response(),
                "missing_ct" => Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from(b"raw-bytes".to_vec()))
                    .unwrap(),
                "oversized_cl" => (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    vec![0xABu8; IntegrationDispatcher::MAX_EMBY_POSTER_BYTES + 1],
                )
                    .into_response(),
                "oversized_chunked" => {
                    let chunk_size = 64 * 1024;
                    let total_chunks =
                        (IntegrationDispatcher::MAX_EMBY_POSTER_BYTES / chunk_size) + 2;
                    let chunks = (0..total_chunks)
                        .map(move |_| Ok::<_, Infallible>(vec![0xCDu8; chunk_size]));
                    Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "image/png")
                        .body(Body::from_stream(futures::stream::iter(chunks)))
                        .unwrap()
                }
                "exact_cap" => {
                    let chunk_size = 64 * 1024;
                    let total_chunks = IntegrationDispatcher::MAX_EMBY_POSTER_BYTES / chunk_size;
                    let chunks = (0..total_chunks)
                        .map(move |_| Ok::<_, Infallible>(vec![0xEFu8; chunk_size]));
                    Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "image/jpeg")
                        .body(Body::from_stream(futures::stream::iter(chunks)))
                        .unwrap()
                }
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }

        let stub_app = Router::new().route("/emby/Items/:item_id/Images/Primary", get(stub_poster));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, stub_app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let srv = EmbyServerConfig {
            id: "emby-test".into(),
            name: "Stub Emby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "test-key".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: vec![],
        };

        for (item_id, expected_ct, expected_body) in [
            ("jpeg", "image/jpeg", b"jpeg-bytes".as_slice()),
            ("png", "image/png", b"png-bytes".as_slice()),
            ("webp", "image/webp", b"webp-bytes".as_slice()),
            ("gif", "image/gif", b"gif-bytes".as_slice()),
            ("avif", "image/avif", b"avif-bytes".as_slice()),
        ] {
            let (body, ctype) = dispatcher
                .proxy_emby_poster(&srv, item_id)
                .await
                .unwrap_or_else(|e| panic!("expected {} to succeed, got {:?}", item_id, e));
            assert_eq!(ctype, expected_ct);
            assert_eq!(body.as_slice(), expected_body);
        }

        let (exact_body, exact_ct) = dispatcher
            .proxy_emby_poster(&srv, "exact_cap")
            .await
            .expect("exact cap should succeed");
        assert_eq!(exact_ct, "image/jpeg");
        assert_eq!(exact_body.len(), IntegrationDispatcher::MAX_EMBY_POSTER_BYTES);

        for rejected_id in ["html", "svg", "missing_ct", "oversized_cl", "oversized_chunked"] {
            assert!(
                dispatcher.proxy_emby_poster(&srv, rejected_id).await.is_err(),
                "expected {} to be rejected",
                rejected_id
            );
        }
    }

    #[tokio::test]
    async fn test_fetch_emby_dashboard_snapshot_concurrent_and_deterministic() {
        use axum::{http::StatusCode, routing::get, Json, Router};

        let mut servers = Vec::new();
        let mut handles = Vec::new();

        for (idx, (uid, movies, series, episodes, shared_id, unique_title)) in [
            ("uid-1", 10, 5, 50, "s1-shared", "Alpha Show"),
            ("uid-2", 20, 8, 80, "s2-shared", "Beta Show"),
        ]
        .into_iter()
        .enumerate()
        {
            let uid_s = uid.to_string();
            let shared_id_s = shared_id.to_string();
            let unique_title_s = unique_title.to_string();
            let srv_label = format!("Emby-{}", idx + 1);
            let lib_loc = format!("/media/lib{}", idx + 1);
            let lib_loc_items = lib_loc.clone();

            let app = Router::new()
                .route(
                    "/emby/System/Info",
                    get({
                        let uid_c = uid_s.clone();
                        let name_c = srv_label.clone();
                        move || async move {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            Json(json!({ "Id": uid_c, "ServerName": name_c }))
                        }
                    }),
                )
                .route(
                    "/emby/Items/Counts",
                    get(move || async move {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        Json(json!({
                            "MovieCount": movies,
                            "SeriesCount": series,
                            "EpisodeCount": episodes
                        }))
                    }),
                )
                .route(
                    "/emby/Library/VirtualFolders",
                    get(move || async move {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        Json(json!([{
                            "Name": format!("Lib-{}", idx + 1),
                            "ItemId": format!("lib-id-{}", idx + 1),
                            "Locations": [lib_loc]
                        }]))
                    }),
                )
                .route(
                    "/emby/Items",
                    get(move || async move {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        Json(json!({
                            "Items": [
                                {
                                    "Id": shared_id_s,
                                    "Name": "Shared Movie (2025)",
                                    "Type": "Movie",
                                    "ProductionYear": 2025,
                                    "ImageTags": { "Primary": "tag1" },
                                    "Path": format!("{}/Shared Movie (2025)/movie.strm", lib_loc_items)
                                },
                                {
                                    "Id": format!("u-{}", idx + 1),
                                    "Name": unique_title_s,
                                    "Type": "Series",
                                    "ProductionYear": 2026,
                                    "ImageTags": { "Primary": "tag2" },
                                    "Path": format!("{}/{}", lib_loc_items, unique_title_s)
                                }
                            ]
                        }))
                    }),
                );

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            handles.push(tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            }));
            servers.push(EmbyServerConfig {
                id: format!("emby-{}", idx + 1),
                name: format!("Emby-{}", idx + 1),
                enabled: true,
                host: format!("http://{}", addr),
                public_host: String::new(),
                api_key: "test-key".into(),
                refresh_on_strm: true,
                refresh_on_metadata: true,
                refresh_on_wash: true,
                time_delay: 0,
                path_mappings: vec![],
            });
        }

        // Add a 3rd server where System/Info fails (500) to verify partial failure isolation
        let failing_app = Router::new()
            .route(
                "/emby/System/Info",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    StatusCode::INTERNAL_SERVER_ERROR
                }),
            )
            .route(
                "/emby/Items/Counts",
                get(|| async { Json(json!({ "MovieCount": 999 })) }),
            )
            .route(
                "/emby/Library/VirtualFolders",
                get(|| async { Json(json!([])) }),
            )
            .route(
                "/emby/Items",
                get(|| async { Json(json!({ "Items": [] })) }),
            );
        let fail_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fail_addr = fail_listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(fail_listener, failing_app).await;
        }));
        servers.push(EmbyServerConfig {
            id: "emby-fail".into(),
            name: "Emby-Fail".into(),
            enabled: true,
            host: format!("http://{}", fail_addr),
            public_host: String::new(),
            api_key: "test-key".into(),
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            time_delay: 0,
            path_mappings: vec![],
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let t0 = Instant::now();
        let (summaries, latest_items, title_poster_map) = dispatcher
            .fetch_emby_dashboard_snapshot(&servers, 10)
            .await;
        let elapsed = t0.elapsed();

        for h in handles {
            h.abort();
        }

        assert!(
            elapsed < Duration::from_millis(250),
            "2 servers x 4 endpoints (100ms each) must run concurrently (<250ms), took {:?}",
            elapsed
        );
        assert_eq!(summaries.len(), 2, "failing server must be skipped");
        assert_eq!(summaries[0].server_id, "emby-1");
        assert_eq!(summaries[0].movie_count, 10);
        assert_eq!(summaries[0].libraries.len(), 1);
        assert_eq!(summaries[1].server_id, "emby-2");
        assert_eq!(summaries[1].movie_count, 20);

        assert_eq!(latest_items.len(), 4);
        assert_eq!(latest_items[0].server_id, "emby-1");
        assert_eq!(latest_items[0].library_name, "Lib-1");
        assert_eq!(latest_items[2].server_id, "emby-2");
        assert_eq!(latest_items[2].library_name, "Lib-2");

        // Deterministic first-server-wins precedence for shared title
        let shared_key = IntegrationDispatcher::normalize_media_title_key("Shared Movie (2025)");
        assert_eq!(
            title_poster_map.get(&shared_key).map(|(p, _)| p.as_str()),
            Some("/api/emby/poster/emby-1/s1-shared")
        );
        let beta_key = IntegrationDispatcher::normalize_media_title_key("Beta Show");
        assert_eq!(
            title_poster_map.get(&beta_key).map(|(p, _)| p.as_str()),
            Some("/api/emby/poster/emby-2/u-2")
        );
    }

    #[tokio::test]
    async fn test_notify_emby_changes_and_manual_force_refresh_concurrent() {
        use axum::{
            extract::Path as AxumPath,
            http::StatusCode,
            routing::{get, post},
            Json, Router,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let item_refresh_hits = Arc::new(AtomicUsize::new(0));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let mut servers = Vec::new();
        let mut handles = Vec::new();

        for idx in 0..2 {
            let hits_c = item_refresh_hits.clone();
            let cur_c = in_flight.clone();
            let max_c = max_in_flight.clone();

            let app = Router::new()
                .route(
                    "/emby/Library/Media/Updated",
                    post(|| async { StatusCode::NO_CONTENT }),
                )
                .route(
                    "/emby/Items",
                    get(|| async {
                        Json(json!({
                            "Items": [
                                { "Id": "item-1" },
                                { "Id": "item-2" },
                                { "Id": "item-3" },
                                { "Id": "item-4" }
                            ]
                        }))
                    }),
                )
                .route(
                    "/emby/Items/:id/Refresh",
                    post(move |AxumPath(_id): AxumPath<String>| {
                        let h = hits_c.clone();
                        let cur = cur_c.clone();
                        let mx = max_c.clone();
                        async move {
                            let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                            mx.fetch_max(now, Ordering::SeqCst);
                            tokio::time::sleep(Duration::from_millis(80)).await;
                            cur.fetch_sub(1, Ordering::SeqCst);
                            h.fetch_add(1, Ordering::SeqCst);
                            StatusCode::NO_CONTENT
                        }
                    }),
                );

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            handles.push(tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            }));
            servers.push(EmbyServerConfig {
                id: format!("srv-{}", idx + 1),
                name: format!("Emby-{}", idx + 1),
                enabled: true,
                host: format!("http://{}", addr),
                public_host: String::new(),
                api_key: "key".into(),
                refresh_on_strm: true,
                refresh_on_metadata: true,
                refresh_on_wash: true,
                time_delay: 1,
                path_mappings: vec![],
            });
        }

        let events = vec![DownstreamChangeEvent {
            action: "wash_upgrade".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Movies/Demo (2026)/Demo.mkv".into(),
            local_path: "/strm/Movies/Demo (2026)/Demo.strm".into(),
            file_size: 2048,
        }];

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let t0 = Instant::now();
        let logs = dispatcher
            .notify_emby_changes(&servers, &events, &["/strm/Movies".into()])
            .await;
        let elapsed = t0.elapsed();

        assert!(
            elapsed < Duration::from_millis(1500),
            "2 servers with 1s delay + 4 refresh items (80ms each) must overlap (<1.5s), took {:?}",
            elapsed
        );
        assert_eq!(item_refresh_hits.load(Ordering::SeqCst), 8);
        assert_eq!(logs.len(), 4);
        assert!(logs[0].contains("Emby-1"));
        assert!(logs[1].contains("ItemId=[item-1,item-2,item-3,item-4]"));
        assert!(logs[2].contains("Emby-2"));
        assert!(logs[3].contains("ItemId=[item-1,item-2,item-3,item-4]"));

        // Verify manual_force_refresh_emby also runs servers & per-item refreshes concurrently
        item_refresh_hits.store(0, Ordering::SeqCst);
        let t1 = Instant::now();
        let manual_logs = dispatcher
            .manual_force_refresh_emby(&servers, None, "/strm/Movies/Demo (2026)/Demo.strm", false, true)
            .await
            .unwrap();
        let manual_elapsed = t1.elapsed();

        for h in handles {
            h.abort();
        }

        assert!(
            manual_elapsed < Duration::from_millis(300),
            "manual_force_refresh_emby across 2 servers x 4 items (80ms each) must run concurrently (<300ms), took {:?}",
            manual_elapsed
        );
        assert_eq!(item_refresh_hits.load(Ordering::SeqCst), 8);
        assert_eq!(manual_logs.len(), 2);
        assert!(manual_logs[0].contains("Emby-1"));
        assert!(manual_logs[1].contains("Emby-2"));
    }

    #[tokio::test]
    async fn test_notify_outbound_webhooks_bounded_concurrent_deterministic_order_and_isolation() {
        use axum::{http::StatusCode, routing::post, Router};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut hooks = Vec::new();
        let mut handles = Vec::new();
        let mut max_in_flight_per_hook = Vec::new();

        for i in 0..2 {
            let cur = Arc::new(AtomicUsize::new(0));
            let mx = Arc::new(AtomicUsize::new(0));
            max_in_flight_per_hook.push(mx.clone());

            let app = Router::new().route(
                "/hook",
                post(move || {
                    let c = cur.clone();
                    let m = mx.clone();
                    async move {
                        let now = c.fetch_add(1, Ordering::SeqCst) + 1;
                        m.fetch_max(now, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        c.fetch_sub(1, Ordering::SeqCst);
                        StatusCode::OK
                    }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            handles.push(tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            }));
            hooks.push(OutboundWebhookConfig {
                id: format!("wh-{}", i),
                name: format!("Hook-{}", i),
                enabled: true,
                url: format!("http://{}/hook", addr),
                format: WebhookFormat::CustomTemplate,
                custom_body_template: String::new(),
                secret: String::new(),
                clear_secret: false,
                headers: HashMap::new(),
                timeout_seconds: 10,
                notify_unmatched: true,
                expand_folder_delete: false,
                regex_mappings: vec![],
                path_mappings: vec![],
            });
        }

        // 8 distinct directories so optimize_downstream_events keeps all 8 events
        let events: Vec<DownstreamChangeEvent> = (1..=8)
            .map(|i| DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: format!("/Drive/Movies/Show{}/ep.mkv", i),
                local_path: format!("/strm/Movies/Show{}/ep.strm", i),
                file_size: 1024,
            })
            .collect();

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let t0 = Instant::now();
        let logs = dispatcher
            .notify_outbound_webhooks(&hooks, "TaskBatch", "drv1", &events, &["/strm/Movies".into()])
            .await;
        let elapsed = t0.elapsed();

        assert!(
            elapsed < Duration::from_millis(350),
            "2 hooks x 8 payloads (100ms each, cap 4/hook) must complete in <350ms, took {:?}",
            elapsed
        );
        for (idx, mx) in max_in_flight_per_hook.iter().enumerate() {
            let peak = mx.load(Ordering::SeqCst);
            assert!(
                peak <= IntegrationDispatcher::MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET,
                "hook {} exceeded per-hook concurrency cap: {}",
                idx,
                peak
            );
            assert!(peak >= 2, "hook {} should overlap requests, peak={}", idx, peak);
        }

        // Deterministic hook order and batch label order
        assert_eq!(logs.len(), 16);
        for b in 0..8 {
            assert_eq!(
                logs[b],
                format!("下游管道 [Hook-0] 投递成功 (批次 {}/8)", b + 1)
            );
            assert_eq!(
                logs[8 + b],
                format!("下游管道 [Hook-1] 投递成功 (批次 {}/8)", b + 1)
            );
        }

        // Partial failure isolation: add a failing hook alongside a healthy hook
        let fail_app = Router::new().route("/hook", post(|| async { StatusCode::INTERNAL_SERVER_ERROR }));
        let fail_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fail_addr = fail_listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(fail_listener, fail_app).await;
        }));
        let mixed_hooks = vec![
            OutboundWebhookConfig {
                id: "wh-fail".into(),
                name: "FailHook".into(),
                enabled: true,
                url: format!("http://{}/hook", fail_addr),
                format: WebhookFormat::NativeJson,
                custom_body_template: String::new(),
                secret: String::new(),
                clear_secret: false,
                headers: HashMap::new(),
                timeout_seconds: 10,
                notify_unmatched: true,
                expand_folder_delete: false,
                regex_mappings: vec![],
                path_mappings: vec![],
            },
            hooks[0].clone(),
        ];
        let mixed_logs = dispatcher
            .notify_outbound_webhooks(&mixed_hooks, "TaskIso", "drv1", &events[..1], &["/strm/Movies".into()])
            .await;

        for h in handles {
            h.abort();
        }

        assert_eq!(mixed_logs.len(), 2);
        assert!(mixed_logs[0].contains("FailHook") && mixed_logs[0].contains("HTTP 500"));
        assert!(mixed_logs[1].contains("Hook-0") && mixed_logs[1].contains("投递成功"));
    }

    #[tokio::test]
    async fn test_broadcast_notification_concurrent_and_wechat_token_cache() {
        use axum::{
            extract::Query,
            http::StatusCode,
            routing::{get, post},
            Json, Router,
        };
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let tg_hits = Arc::new(AtomicUsize::new(0));
        let wc_token_hits = Arc::new(AtomicUsize::new(0));
        let wc_send_hits = Arc::new(AtomicUsize::new(0));
        let cm_hits = Arc::new(AtomicUsize::new(0));
        let expire_next_code = Arc::new(AtomicUsize::new(0)); // 0 = ok, 42001 / 40014 = return that errcode once
        let fail_custom = Arc::new(AtomicBool::new(false));
        let token_seq = Arc::new(AtomicUsize::new(0));
        let short_ttl = Arc::new(AtomicBool::new(false));

        let app = Router::new()
            .route(
                "/botTEST_TOKEN/sendMessage",
                post({
                    let h = tg_hits.clone();
                    move || async move {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        h.fetch_add(1, Ordering::SeqCst);
                        Json(json!({ "ok": true }))
                    }
                }),
            )
            .route(
                "/cgi-bin/gettoken",
                get({
                    let h = wc_token_hits.clone();
                    let seq = token_seq.clone();
                    let sttl = short_ttl.clone();
                    move || async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        let n = seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let expires_in = if sttl.load(Ordering::SeqCst) { 250 } else { 7200 };
                        Json(json!({
                            "errcode": 0,
                            "errmsg": "ok",
                            "access_token": format!("tok-{}", n),
                            "expires_in": expires_in
                        }))
                    }
                }),
            )
            .route(
                "/cgi-bin/message/send",
                post({
                    let h = wc_send_hits.clone();
                    let exp = expire_next_code.clone();
                    move |Query(_q): Query<HashMap<String, String>>| async move {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        h.fetch_add(1, Ordering::SeqCst);
                        let code = exp.swap(0, Ordering::SeqCst);
                        if code != 0 {
                            Json(json!({ "errcode": code, "errmsg": "token expired" }))
                        } else {
                            Json(json!({ "errcode": 0, "errmsg": "ok" }))
                        }
                    }
                }),
            )
            .route(
                "/custom-notify",
                post({
                    let h = cm_hits.clone();
                    let fail = fail_custom.clone();
                    move || async move {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        h.fetch_add(1, Ordering::SeqCst);
                        if fail.load(Ordering::SeqCst) {
                            StatusCode::INTERNAL_SERVER_ERROR
                        } else {
                            StatusCode::OK
                        }
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base_url = format!("http://{}", addr);

        let dispatcher = IntegrationDispatcher::new()
            .unwrap()
            .with_telegram_api_base(base_url.clone());

        let mut cfg = AppConfig::default();
        cfg.telegram.enabled = true;
        cfg.telegram.bot_token = "TEST_TOKEN".into();
        cfg.telegram.chat_id = "12345".into();
        cfg.telegram.use_google_proxy = false;

        cfg.wechat.enabled = true;
        cfg.wechat.mode = "app".into();
        cfg.wechat.corpid = "corp-1".into();
        cfg.wechat.appsecret = "sec-1".into();
        cfg.wechat.agentid = "1000002".into();
        cfg.wechat.proxy_url = base_url.clone();

        cfg.custom_notify.enabled = true;
        cfg.custom_notify.name = "CustomHook".into();
        cfg.custom_notify.url = format!("{}/custom-notify", base_url);

        // 1. All 3 channels overlap concurrently and return in [Telegram, WeChat, Custom] order
        let t0 = Instant::now();
        let results = dispatcher
            .broadcast_notification(&cfg, &dispatcher.lan_client, "sync_task", "Title", "Body")
            .await;
        let elapsed = t0.elapsed();

        assert!(
            elapsed < Duration::from_millis(320),
            "Telegram + WeChat + Custom (150ms each) must run concurrently (<320ms), took {:?}",
            elapsed
        );
        assert_eq!(tg_hits.load(Ordering::SeqCst), 1);
        assert_eq!(wc_token_hits.load(Ordering::SeqCst), 1);
        assert_eq!(wc_send_hits.load(Ordering::SeqCst), 1);
        assert_eq!(cm_hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            results,
            vec![
                "Telegram 消息推送成功".to_string(),
                "企业微信应用消息推送成功".to_string(),
                "CustomHook 推送成功".to_string(),
            ]
        );

        // 2. Second WeChat message via cloned dispatcher reuses cached token (0 extra /cgi-bin/gettoken calls)
        let cloned_dispatcher = dispatcher.clone();
        let second_msg = cloned_dispatcher
            .send_wechat(&cfg.wechat, "second message")
            .await
            .unwrap();
        assert_eq!(second_msg, "企业微信应用消息推送成功");
        assert_eq!(
            wc_token_hits.load(Ordering::SeqCst),
            1,
            "second WeChat send must reuse cached access_token without hitting /cgi-bin/gettoken"
        );
        assert_eq!(wc_send_hits.load(Ordering::SeqCst), 2);

        // 3. Expired token errcode 42001 invalidates cache, refreshes once, and retries once
        expire_next_code.store(42001, Ordering::SeqCst);
        let retried_42001 = dispatcher
            .send_wechat(&cfg.wechat, "after 42001")
            .await
            .unwrap();
        assert_eq!(retried_42001, "企业微信应用消息推送成功");
        assert_eq!(wc_token_hits.load(Ordering::SeqCst), 2);
        assert_eq!(wc_send_hits.load(Ordering::SeqCst), 4);

        // 4. Invalid token errcode 40014 also invalidates cache, refreshes once, and retries once
        expire_next_code.store(40014, Ordering::SeqCst);
        let retried_40014 = dispatcher
            .send_wechat(&cfg.wechat, "after 40014")
            .await
            .unwrap();
        assert_eq!(retried_40014, "企业微信应用消息推送成功");
        assert_eq!(wc_token_hits.load(Ordering::SeqCst), 3);
        assert_eq!(wc_send_hits.load(Ordering::SeqCst), 6);

        // 5. Partial failure isolation in broadcast_notification
        fail_custom.store(true, Ordering::SeqCst);
        let iso_results = dispatcher
            .broadcast_notification(&cfg, &dispatcher.lan_client, "sync_task", "Title", "Body")
            .await;
        assert_eq!(iso_results.len(), 3);
        assert_eq!(iso_results[0], "Telegram 消息推送成功");
        assert_eq!(iso_results[1], "企业微信应用消息推送成功");
        assert!(iso_results[2].contains("自定义通知发送失败"));

        // 6. Token with expires_in <= 300s refresh margin is not reused
        short_ttl.store(true, Ordering::SeqCst);
        let mut short_wc = cfg.wechat.clone();
        short_wc.corpid = "corp-short".into();
        dispatcher.send_wechat(&short_wc, "short 1").await.unwrap();
        let hits_after_first = wc_token_hits.load(Ordering::SeqCst);
        dispatcher.send_wechat(&short_wc, "short 2").await.unwrap();
        assert_eq!(
            wc_token_hits.load(Ordering::SeqCst),
            hits_after_first + 1,
            "token with expires_in <= 300s must not be reused from cache"
        );

        server_handle.abort();
    }

    #[tokio::test]
    async fn test_wechat_security_no_secret_leak_in_errors_or_debug() {
        // 1. Redacted Debug on cache key and cached token
        let key = WeChatTokenKey {
            proxy: "https://qyapi.weixin.qq.com".into(),
            corpid: "corp-debug".into(),
            appsecret: "SUPER_SECRET_APPSECRET_999".into(),
        };
        let key_dbg = format!("{:?}", key);
        assert!(
            !key_dbg.contains("SUPER_SECRET_APPSECRET_999"),
            "WeChatTokenKey Debug must not leak appsecret: {}",
            key_dbg
        );
        assert!(key_dbg.contains("[REDACTED]"));

        let cached = CachedWeChatToken {
            access_token: "SUPER_SECRET_ACCESS_TOKEN_888".into(),
            expires_at: Instant::now() + Duration::from_secs(600),
        };
        let cached_dbg = format!("{:?}", cached);
        assert!(
            !cached_dbg.contains("SUPER_SECRET_ACCESS_TOKEN_888"),
            "CachedWeChatToken Debug must not leak access_token: {}",
            cached_dbg
        );
        assert!(cached_dbg.contains("[REDACTED]"));

        // Bind and immediately drop a TCP listener to get a guaranteed-refused local port
        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = closed_listener.local_addr().unwrap();
        drop(closed_listener);
        let dead_base = format!("http://{}", closed_addr);

        let dispatcher = IntegrationDispatcher::new()
            .unwrap()
            .with_telegram_api_base(dead_base.clone());

        // 2. get_wechat_access_token transport error must not leak corpsecret
        let mut wc = WeChatChannelConfig::default();
        wc.enabled = true;
        wc.mode = "app".into();
        wc.corpid = "corp-leak".into();
        wc.appsecret = "SECRET_CORPSECRET_XYZ".into();
        wc.proxy_url = dead_base.clone();

        let err = dispatcher
            .send_wechat(&wc, "hello")
            .await
            .expect_err("dead port must fail");
        let err_str = err.to_string();
        assert!(
            !err_str.contains("SECRET_CORPSECRET_XYZ"),
            "gettoken transport error leaked corpsecret: {}",
            err_str
        );

        // 3. send_wechat message/send transport error must not leak access_token
        dispatcher.wechat_token_cache.write().insert(
            WeChatTokenKey {
                proxy: dead_base.clone(),
                corpid: "corp-leak".into(),
                appsecret: "SECRET_CORPSECRET_XYZ".into(),
            },
            CachedWeChatToken {
                access_token: "SECRET_ACCESS_TOKEN_ABC".into(),
                expires_at: Instant::now() + Duration::from_secs(600),
            },
        );
        let send_err = dispatcher
            .send_wechat(&wc, "hello")
            .await
            .expect_err("dead port must fail");
        let send_err_str = send_err.to_string();
        assert!(
            !send_err_str.contains("SECRET_ACCESS_TOKEN_ABC"),
            "message/send transport error leaked access_token: {}",
            send_err_str
        );

        // 4. webhook_bot transport error must not leak bot_webhook_key
        let mut bot_wc = WeChatChannelConfig::default();
        bot_wc.enabled = true;
        bot_wc.mode = "webhook_bot".into();
        bot_wc.bot_webhook_key = "SECRET_WEBHOOK_BOT_KEY_777".into();
        bot_wc.proxy_url = dead_base.clone();
        let bot_err = dispatcher
            .send_wechat(&bot_wc, "hello")
            .await
            .expect_err("dead port must fail");
        let bot_err_str = bot_err.to_string();
        assert!(
            !bot_err_str.contains("SECRET_WEBHOOK_BOT_KEY_777"),
            "webhook_bot transport error leaked key: {}",
            bot_err_str
        );

        // 5. Telegram transport error must not leak bot_token
        let mut tg = TelegramChannelConfig::default();
        tg.enabled = true;
        tg.bot_token = "SECRET_TELEGRAM_BOT_TOKEN_555".into();
        tg.chat_id = "12345".into();
        let tg_err = dispatcher
            .send_telegram(&dispatcher.lan_client, &tg, "hello")
            .await
            .expect_err("dead port must fail");
        let tg_err_str = tg_err.to_string();
        assert!(
            !tg_err_str.contains("SECRET_TELEGRAM_BOT_TOKEN_555"),
            "Telegram transport error leaked bot_token: {}",
            tg_err_str
        );
    }

    #[tokio::test]
    async fn test_wechat_token_cache_single_flight_compare_and_evict_40001_and_bounding() {
        use axum::{
            extract::Query,
            routing::{get, post},
            Json, Router,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let token_hits = Arc::new(AtomicUsize::new(0));
        let send_hits = Arc::new(AtomicUsize::new(0));
        let min_valid_token_gen = Arc::new(AtomicUsize::new(1));

        let app = Router::new()
            .route(
                "/cgi-bin/gettoken",
                get({
                    let h = token_hits.clone();
                    move || async move {
                        tokio::time::sleep(Duration::from_millis(80)).await;
                        let n = h.fetch_add(1, Ordering::SeqCst) + 1;
                        Json(json!({
                            "errcode": 0,
                            "errmsg": "ok",
                            "access_token": format!("tok-gen-{}", n),
                            "expires_in": 7200
                        }))
                    }
                }),
            )
            .route(
                "/cgi-bin/message/send",
                post({
                    let h = send_hits.clone();
                    let min_gen = min_valid_token_gen.clone();
                    move |Query(q): Query<HashMap<String, String>>| async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        let tok = q.get("access_token").cloned().unwrap_or_default();
                        let gen = tok
                            .strip_prefix("tok-gen-")
                            .and_then(|s| s.parse::<usize>().ok())
                            .unwrap_or(0);
                        if gen < min_gen.load(Ordering::SeqCst) {
                            Json(json!({ "errcode": 40001, "errmsg": "invalid credential" }))
                        } else {
                            Json(json!({ "errcode": 0, "errmsg": "ok" }))
                        }
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base_url = format!("http://{}", addr);

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let mut wc = WeChatChannelConfig::default();
        wc.enabled = true;
        wc.mode = "app".into();
        wc.corpid = "corp-sf".into();
        wc.appsecret = "sec-sf".into();
        wc.agentid = "1000002".into();
        wc.proxy_url = base_url.clone();

        // 1. Cold-cache single-flight: 6 concurrent sends must trigger only 1 /cgi-bin/gettoken call
        let mut futs = Vec::new();
        for i in 0..6 {
            let d = dispatcher.clone();
            let w = wc.clone();
            futs.push(tokio::spawn(async move {
                d.send_wechat(&w, &format!("msg-{}", i)).await
            }));
        }
        for f in futs {
            assert_eq!(f.await.unwrap().unwrap(), "企业微信应用消息推送成功");
        }
        assert_eq!(
            token_hits.load(Ordering::SeqCst),
            1,
            "6 concurrent cold sends must single-flight to exactly 1 gettoken call"
        );
        assert_eq!(send_hits.load(Ordering::SeqCst), 6);

        // 2. Compare-and-evict: stale token must NOT evict newer cached token
        dispatcher.invalidate_wechat_token(&base_url, "corp-sf", "sec-sf", "tok-gen-0");
        assert!(
            dispatcher
                .wechat_token_cache
                .read()
                .contains_key(&WeChatTokenKey {
                    proxy: base_url.clone(),
                    corpid: "corp-sf".into(),
                    appsecret: "sec-sf".into(),
                }),
            "invalidate_wechat_token must not evict a newer token"
        );

        // 3. Concurrent errcode 40001 (superseded token): 4 concurrent sends fail with 40001
        //    and single-flight refresh to tok-gen-2 with exactly 1 additional gettoken call.
        min_valid_token_gen.store(2, Ordering::SeqCst);
        let mut retry_futs = Vec::new();
        for i in 0..4 {
            let d = dispatcher.clone();
            let w = wc.clone();
            retry_futs.push(tokio::spawn(async move {
                d.send_wechat(&w, &format!("retry-40001-{}", i)).await
            }));
        }
        for f in retry_futs {
            assert_eq!(f.await.unwrap().unwrap(), "企业微信应用消息推送成功");
        }
        assert_eq!(
            token_hits.load(Ordering::SeqCst),
            2,
            "4 concurrent 40001 retries must single-flight to exactly 1 additional gettoken call"
        );

        // 4. Cache pruning & bounding: expired entries are pruned and live entries stay <= MAX
        {
            let mut guard = dispatcher.wechat_token_cache.write();
            guard.insert(
                WeChatTokenKey {
                    proxy: base_url.clone(),
                    corpid: "expired-corp".into(),
                    appsecret: "expired-sec".into(),
                },
                CachedWeChatToken {
                    access_token: "tok-expired".into(),
                    expires_at: Instant::now() - Duration::from_secs(10),
                },
            );
            for i in 0..IntegrationDispatcher::WECHAT_TOKEN_CACHE_MAX_ENTRIES {
                guard.insert(
                    WeChatTokenKey {
                        proxy: base_url.clone(),
                        corpid: format!("corp-pad-{}", i),
                        appsecret: "pad-sec".into(),
                    },
                    CachedWeChatToken {
                        access_token: format!("tok-pad-{}", i),
                        expires_at: Instant::now() + Duration::from_secs(100 + i as u64),
                    },
                );
            }
        }
        let mut new_wc = wc.clone();
        new_wc.corpid = "corp-new-bounded".into();
        dispatcher.send_wechat(&new_wc, "bound check").await.unwrap();
        {
            let guard = dispatcher.wechat_token_cache.read();
            assert!(
                guard.len() <= IntegrationDispatcher::WECHAT_TOKEN_CACHE_MAX_ENTRIES,
                "cache size {} exceeded max {}",
                guard.len(),
                IntegrationDispatcher::WECHAT_TOKEN_CACHE_MAX_ENTRIES
            );
            assert!(
                !guard.contains_key(&WeChatTokenKey {
                    proxy: base_url.clone(),
                    corpid: "expired-corp".into(),
                    appsecret: "expired-sec".into(),
                }),
                "expired cache entry must be pruned on insert"
            );
        }

        server_handle.abort();
    }

    #[tokio::test]
    async fn test_emby_server_info_libraries_and_error_handling() {
        use axum::{extract::Query, http::StatusCode, routing::get, Json, Router};
        use std::sync::atomic::{AtomicBool, Ordering};

        let seen_key = Arc::new(Mutex::new(String::new()));
        let fail_info = Arc::new(AtomicBool::new(false));

        let app = Router::new()
            .route(
                "/emby/System/Info",
                get({
                    let sk = seen_key.clone();
                    let fi = fail_info.clone();
                    move |Query(q): Query<HashMap<String, String>>| async move {
                        *sk.lock() = q.get("api_key").cloned().unwrap_or_default();
                        if fi.load(Ordering::SeqCst) {
                            return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "bad key" })));
                        }
                        (
                            StatusCode::OK,
                            Json(json!({
                                "ServerName": "LivingRoom-Emby",
                                "Version": "4.8.10.0",
                                "OperatingSystemDisplayName": "Linux"
                            })),
                        )
                    }
                }),
            )
            .route(
                "/emby/Library/VirtualFolders",
                get(|| async {
                    Json(json!([
                        {
                            "Name": "Anime",
                            "ItemId": "lib-anime",
                            "Locations": ["/media/anime", "/media/anime2"]
                        }
                    ]))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let mut srv = EmbyServerConfig {
            id: "e1".into(),
            name: "Main".into(),
            enabled: true,
            host: format!("http://{}/", addr),
            public_host: String::new(),
            api_key: "secret-emby-key".into(),
            time_delay: 0,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: vec![],
        };

        let res = dispatcher.test_emby_server(&srv).await.unwrap();
        assert_eq!(seen_key.lock().as_str(), "secret-emby-key");
        assert_eq!(res.server_name, "LivingRoom-Emby");
        assert_eq!(res.version, "4.8.10.0");
        assert_eq!(res.operating_system, "Linux");
        assert_eq!(res.libraries.len(), 1);
        assert_eq!(res.libraries[0].name, "Anime");
        assert_eq!(res.libraries[0].item_id, "lib-anime");
        assert_eq!(
            res.libraries[0].locations,
            vec!["/media/anime", "/media/anime2"]
        );

        // Non-success HTTP status returns error
        fail_info.store(true, Ordering::SeqCst);
        let err = dispatcher.test_emby_server(&srv).await.unwrap_err();
        assert!(err.to_string().contains("401"));

        // Empty api_key is rejected before network call
        srv.api_key.clear();
        let empty_err = dispatcher.test_emby_server(&srv).await.unwrap_err();
        assert!(empty_err.to_string().contains("API Key"));

        handle.abort();
    }

    #[tokio::test]
    async fn test_emby_notify_filtering_manual_fallback_and_poster_validation() {
        use axum::{
            extract::{Path as AxumPath, Query},
            http::{header, StatusCode},
            routing::{get, post},
            Json, Router,
        };

        let updated_payloads = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
        let poster_queries = Arc::new(Mutex::new(Vec::<HashMap<String, String>>::new()));

        let app = Router::new()
            .route(
                "/emby/Library/Media/Updated",
                post({
                    let up = updated_payloads.clone();
                    move |Json(body): Json<serde_json::Value>| async move {
                        up.lock().push(body);
                        StatusCode::NO_CONTENT
                    }
                }),
            )
            .route(
                "/emby/Items",
                get(|| async { Json(json!({ "Items": [] })) }),
            )
            .route(
                "/emby/Items/:item_id/Images/Primary",
                get({
                    let pq = poster_queries.clone();
                    move |AxumPath(_id): AxumPath<String>,
                          Query(q): Query<HashMap<String, String>>| async move {
                        pq.lock().push(q);
                        ([(header::CONTENT_TYPE, "image/jpeg")], b"img-ok".to_vec())
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let srv = EmbyServerConfig {
            id: "emby-a".into(),
            name: "Emby-A".into(),
            enabled: true,
            host: format!("http://{}/", addr),
            public_host: "https://emby.example.com/".into(),
            api_key: "k-123".into(),
            time_delay: 0,
            refresh_on_strm: true,
            refresh_on_metadata: false,
            refresh_on_wash: true,
            path_mappings: vec![PathRule {
                from_prefix: "/local/strm".into(),
                to_prefix: "/emby/media".into(),
            }],
        };

        // 1. notify_emby_changes honors refresh_on_metadata=false, path_mappings, and UpdateType
        let events = vec![
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/Movies/A/a.mkv".into(),
                local_path: "/local/strm/Movies/A/a.strm".into(),
                file_size: 10,
            },
            DownstreamChangeEvent {
                action: "delete".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/Movies/B/b.mkv".into(),
                local_path: "/local/strm/Movies/B/b.strm".into(),
                file_size: 0,
            },
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "metadata".into(),
                is_dir: false,
                cloud_rel_path: "/Movies/C/poster.jpg".into(),
                local_path: "/local/strm/Movies/C/poster.jpg".into(),
                file_size: 50,
            },
        ];
        let logs = dispatcher
            .notify_emby_changes(&[srv.clone()], &events, &["/local/strm/Movies".into()])
            .await;
        assert_eq!(logs.len(), 1);
        assert!(logs[0].contains("2 条变更"));
        {
            let recorded = updated_payloads.lock();
            assert_eq!(recorded.len(), 1);
            let updates = recorded[0]["Updates"].as_array().unwrap();
            assert_eq!(updates.len(), 2);
            assert!(updates
                .iter()
                .any(|u| u["Path"] == "/emby/media/Movies/A/a.strm" && u["UpdateType"] == "Created"));
            assert!(updates
                .iter()
                .any(|u| u["Path"] == "/emby/media/Movies/B/b.strm" && u["UpdateType"] == "Deleted"));
        }

        // 2. manual_force_refresh_emby falls back to /emby/Library/Media/Updated when Items is empty
        let manual = dispatcher
            .manual_force_refresh_emby(&[srv.clone()], Some("emby-a"), "/local/strm/Movies/A", true, true)
            .await
            .unwrap();
        assert_eq!(manual.len(), 1);
        assert!(manual[0].contains("/Library/Media/Updated"));
        assert!(manual[0].contains("/emby/media/Movies/A"));

        // Non-matching server_id returns error
        assert!(dispatcher
            .manual_force_refresh_emby(&[srv.clone()], Some("unknown-id"), "/local/strm/Movies/A", false, false)
            .await
            .is_err());

        // 3. proxy_emby_poster rejects invalid item_id and sends maxWidth=340, quality=85, api_key
        for bad_id in ["", "../etc/passwd", "foo/bar", "id with space", "a?b=c"] {
            let err = dispatcher
                .proxy_emby_poster(&srv, bad_id)
                .await
                .unwrap_err();
            assert!(
                err.to_string().contains("非法 Emby ItemId"),
                "expected invalid item_id error for {:?}, got {}",
                bad_id,
                err
            );
        }
        let (bytes, ct) = dispatcher.proxy_emby_poster(&srv, "item_42-ok").await.unwrap();
        assert_eq!(bytes, b"img-ok");
        assert_eq!(ct, "image/jpeg");
        {
            let qs = poster_queries.lock();
            assert_eq!(qs.len(), 1);
            assert_eq!(qs[0].get("maxWidth").map(String::as_str), Some("340"));
            assert_eq!(qs[0].get("quality").map(String::as_str), Some("85"));
            assert_eq!(qs[0].get("api_key").map(String::as_str), Some("k-123"));
        }

        handle.abort();
    }

    #[tokio::test]
    async fn test_notify_outbound_webhooks_all_formats_chunking_headers_and_hmac() {
        use axum::{body::Bytes, http::HeaderMap, routing::post, Router};

        #[derive(Clone)]
        struct CapturedReq {
            headers: HashMap<String, String>,
            body: Vec<u8>,
        }

        let captured = Arc::new(Mutex::new(Vec::<CapturedReq>::new()));
        let app = Router::new().route(
            "/hook",
            post({
                let cap = captured.clone();
                move |headers: HeaderMap, body: Bytes| async move {
                    let mut hmap = HashMap::new();
                    for (k, v) in &headers {
                        if let Ok(s) = v.to_str() {
                            hmap.insert(k.as_str().to_ascii_lowercase(), s.to_string());
                        }
                    }
                    cap.lock().push(CapturedReq {
                        headers: hmap,
                        body: body.to_vec(),
                    });
                    axum::http::StatusCode::OK
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let secret = "webhook-hmac-secret";
        let mut custom_headers = HashMap::new();
        custom_headers.insert("X-Custom-Token".into(), "tok-999".into());

        // 1. NativeJson format + custom header + User-Agent + HMAC-SHA256
        let native_hook = OutboundWebhookConfig {
            id: "h-native".into(),
            name: "NativeHook".into(),
            enabled: true,
            url: format!("http://{}/hook", addr),
            format: WebhookFormat::NativeJson,
            custom_body_template: String::new(),
            secret: secret.into(),
            clear_secret: false,
            headers: custom_headers.clone(),
            path_mappings: vec![],
            regex_mappings: vec![],
            notify_unmatched: true,
            expand_folder_delete: false,
            timeout_seconds: 10,
        };
        let single_ev = vec![DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Movies/Demo/demo.mkv".into(),
            local_path: "/strm/Movies/Demo/demo.strm".into(),
            file_size: 4096,
        }];
        let logs = dispatcher
            .notify_outbound_webhooks(&[native_hook], "MyTask", "drv-1", &single_ev, &[])
            .await;
        assert_eq!(logs, vec!["下游管道 [NativeHook] 投递成功"]);
        {
            let reqs = captured.lock();
            assert_eq!(reqs.len(), 1);
            assert_eq!(
                reqs[0].headers.get("user-agent").map(String::as_str),
                Some("clouddrive2/0.9.8 StrmFlow/0.2.0")
            );
            assert_eq!(
                reqs[0].headers.get("x-custom-token").map(String::as_str),
                Some("tok-999")
            );
            let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
            mac.update(&reqs[0].body);
            let expected_sig = format!(
                "sha256={}",
                mac.finalize()
                    .into_bytes()
                    .iter()
                    .map(|b| format!("{:02x}", b))
                    .collect::<String>()
            );
            assert_eq!(
                reqs[0].headers.get("x-strmflow-signature").map(String::as_str),
                Some(expected_sig.as_str())
            );
            let parsed: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
            assert_eq!(parsed["event"], "strmflow.file_changes");
            assert_eq!(parsed["task_name"], "MyTask");
            assert_eq!(parsed["drive_id"], "drv-1");
            assert_eq!(parsed["changes"][0]["cloud_path"], "/Movies/Demo/demo.mkv");
            assert_eq!(parsed["changes"][0]["file_size"], 4096);
        }

        // 2. Clouddrive2Compat chunking: 25 events -> 2 chunks (20 + 5)
        captured.lock().clear();
        let cd2_hook = OutboundWebhookConfig {
            id: "h-cd2".into(),
            name: "CD2Hook".into(),
            enabled: true,
            url: format!("http://{}/hook", addr),
            format: WebhookFormat::Clouddrive2Compat,
            custom_body_template: String::new(),
            secret: String::new(),
            clear_secret: false,
            headers: HashMap::new(),
            path_mappings: vec![],
            regex_mappings: vec![],
            notify_unmatched: true,
            expand_folder_delete: false,
            timeout_seconds: 10,
        };
        let chunk_events: Vec<DownstreamChangeEvent> = (1..=25)
            .map(|i| DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: format!("/Movies/Show{}/ep.mkv", i),
                local_path: format!("/strm/Movies/Show{}/ep.strm", i),
                file_size: 100,
            })
            .collect();
        let cd2_logs = dispatcher
            .notify_outbound_webhooks(&[cd2_hook], "MyTask", "drv-1", &chunk_events, &[])
            .await;
        assert_eq!(cd2_logs.len(), 2);
        assert!(cd2_logs[0].contains("(批次 1/2)"));
        assert!(cd2_logs[1].contains("(批次 2/2)"));
        {
            let reqs = captured.lock();
            assert_eq!(reqs.len(), 2);
            let mut sizes: Vec<usize> = reqs
                .iter()
                .map(|r| {
                    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
                    v["data"].as_array().unwrap().len()
                })
                .collect();
            sizes.sort();
            assert_eq!(sizes, vec![5, 20]);
        }

        // 3. CustomTemplate placeholders & notify_unmatched=false filtering
        captured.lock().clear();
        let tpl_hook = OutboundWebhookConfig {
            id: "h-tpl".into(),
            name: "TplHook".into(),
            enabled: true,
            url: format!("http://{}/hook", addr),
            format: WebhookFormat::CustomTemplate,
            custom_body_template:
                r#"{"act":"{{ACTION}}","cp":"{{FILE_PATH}}","lp":"{{LOCAL_PATH}}","dir":{{IS_DIR}},"sz":{{FILE_SIZE}},"t":"{{TASK_NAME}}"}"#
                    .into(),
            secret: String::new(),
            clear_secret: false,
            headers: HashMap::new(),
            path_mappings: vec![PathRule {
                from_prefix: "/Movies".into(),
                to_prefix: "/MountedMovies".into(),
            }],
            regex_mappings: vec![],
            notify_unmatched: false,
            expand_folder_delete: false,
            timeout_seconds: 10,
        };
        let mixed_events = vec![
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/Movies/Demo/demo.mkv".into(),
                local_path: "/strm/Movies/Demo/demo.strm".into(),
                file_size: 4096,
            },
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/Other/Skip/skip.mkv".into(),
                local_path: "/strm/Other/Skip/skip.strm".into(),
                file_size: 512,
            },
        ];
        let tpl_logs = dispatcher
            .notify_outbound_webhooks(&[tpl_hook], "TplTask", "drv-1", &mixed_events, &[])
            .await;
        assert_eq!(tpl_logs, vec!["下游管道 [TplHook] 投递成功"]);
        {
            let reqs = captured.lock();
            assert_eq!(reqs.len(), 1);
            let parsed: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
            assert_eq!(parsed["act"], "create");
            assert_eq!(parsed["cp"], "/MountedMovies/Demo/demo.mkv");
            assert_eq!(parsed["lp"], "/strm/Movies/Demo/demo.strm");
            assert_eq!(parsed["dir"], false);
            assert_eq!(parsed["sz"], 4096);
            assert_eq!(parsed["t"], "TplTask");
        }

        handle.abort();
    }

    #[tokio::test]
    async fn test_notifications_category_gating_filter_words_wechat_bot_and_custom_get_post() {
        use axum::{
            body::Bytes,
            extract::Query,
            http::{HeaderMap, StatusCode},
            routing::{get, post},
            Json, Router,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        // Unit tests for hit_filter_words (regex + invalid-regex literal fallback)
        assert!(IntegrationDispatcher::hit_filter_words(
            "Episode 01 [Trailer] added",
            "\\[Trailer\\]"
        ));
        assert!(IntegrationDispatcher::hit_filter_words(
            "Contains [unclosed literal",
            "[unclosed"
        ));
        assert!(!IntegrationDispatcher::hit_filter_words(
            "Normal movie sync",
            "Trailer\nSample"
        ));

        let tg_hits = Arc::new(AtomicUsize::new(0));
        let bot_hits = Arc::new(AtomicUsize::new(0));
        let last_bot_key = Arc::new(Mutex::new(String::new()));
        let last_get_query = Arc::new(Mutex::new(HashMap::<String, String>::new()));
        let last_post_body = Arc::new(Mutex::new(String::new()));
        let last_custom_header = Arc::new(Mutex::new(String::new()));

        let app = Router::new()
            .route(
                "/botTG_TOK/sendMessage",
                post({
                    let h = tg_hits.clone();
                    move || async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        Json(json!({ "ok": true }))
                    }
                }),
            )
            .route(
                "/cgi-bin/webhook/send",
                post({
                    let h = bot_hits.clone();
                    let lk = last_bot_key.clone();
                    move |Query(q): Query<HashMap<String, String>>, Json(body): Json<serde_json::Value>| async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        *lk.lock() = q.get("key").cloned().unwrap_or_default();
                        assert_eq!(body["msgtype"], "text");
                        Json(json!({ "errcode": 0, "errmsg": "ok" }))
                    }
                }),
            )
            .route(
                "/custom-get",
                get({
                    let lq = last_get_query.clone();
                    let lh = last_custom_header.clone();
                    move |headers: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                        *lq.lock() = q;
                        *lh.lock() = headers
                            .get("x-notify-auth")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or_default()
                            .to_string();
                        StatusCode::OK
                    }
                }),
            )
            .route(
                "/custom-post",
                post({
                    let lb = last_post_body.clone();
                    let lh = last_custom_header.clone();
                    move |headers: HeaderMap, body: Bytes| async move {
                        *lb.lock() = String::from_utf8_lossy(&body).to_string();
                        *lh.lock() = headers
                            .get("x-notify-auth")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or_default()
                            .to_string();
                        StatusCode::OK
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base = format!("http://{}/", addr);

        let dispatcher = IntegrationDispatcher::new()
            .unwrap()
            .with_telegram_api_base(base.clone());

        let mut cfg = AppConfig::default();
        cfg.telegram.enabled = true;
        cfg.telegram.bot_token = "TG_TOK".into();
        cfg.telegram.chat_id = "999".into();
        cfg.telegram.notify_realtime_strm = false;
        cfg.telegram.notify_sync_task = true;
        cfg.telegram.filter_words = "IGNORE_ME".into();

        cfg.wechat.enabled = true;
        cfg.wechat.mode = "webhook_bot".into();
        cfg.wechat.proxy_url = base.clone();
        cfg.wechat.bot_webhook_key = "bot-key-xyz".into();
        cfg.wechat.notify_realtime_strm = true;
        cfg.wechat.notify_sync_task = false;
        cfg.wechat.filter_words = "SKIP_WC".into();

        // 1. Category gating: realtime_strm sends to WeChat bot only, not Telegram
        let res_rt = dispatcher
            .broadcast_notification(&cfg, &dispatcher.lan_client, "realtime_strm", "Sync", "New ep")
            .await;
        assert_eq!(res_rt, vec!["企业微信群机器人推送成功"]);
        assert_eq!(tg_hits.load(Ordering::SeqCst), 0);
        assert_eq!(bot_hits.load(Ordering::SeqCst), 1);
        assert_eq!(last_bot_key.lock().as_str(), "bot-key-xyz");

        // 2. Filter words suppress matching non-test notifications
        let res_filtered = dispatcher
            .broadcast_notification(
                &cfg,
                &dispatcher.lan_client,
                "sync_task",
                "Title",
                "Contains IGNORE_ME token",
            )
            .await;
        assert!(res_filtered.is_empty());
        assert_eq!(tg_hits.load(Ordering::SeqCst), 0);

        // 3. Category "test" bypasses enabled=false and filter_words
        cfg.telegram.enabled = false;
        cfg.wechat.enabled = false;
        let res_test = dispatcher
            .broadcast_notification(
                &cfg,
                &dispatcher.lan_client,
                "test",
                "Test",
                "IGNORE_ME and SKIP_WC",
            )
            .await;
        assert_eq!(
            res_test,
            vec![
                "Telegram 消息推送成功".to_string(),
                "企业微信群机器人推送成功".to_string(),
            ]
        );

        // 4. Empty webhook_bot key returns error
        let mut empty_bot = cfg.wechat.clone();
        empty_bot.bot_webhook_key.clear();
        assert!(dispatcher.send_wechat(&empty_bot, "hi").await.is_err());

        // 5. send_custom_notify GET and POST paths
        let mut hdrs = HashMap::new();
        hdrs.insert("X-Notify-Auth".into(), "secret-hdr".into());
        let custom_get = CustomMessageNotifyConfig {
            enabled: true,
            name: "BarkGet".into(),
            url: format!("{}custom-get?t={{{{title}}}}&c={{{{content}}}}", base),
            method: "GET".into(),
            body_template: String::new(),
            headers: hdrs.clone(),
        };
        let get_msg = dispatcher
            .send_custom_notify(&custom_get, "Hello World", "Line 1&2")
            .await
            .unwrap();
        assert_eq!(get_msg, "BarkGet 推送成功");
        assert_eq!(
            last_get_query.lock().get("t").map(String::as_str),
            Some("Hello World")
        );
        assert_eq!(
            last_get_query.lock().get("c").map(String::as_str),
            Some("Line 1&2")
        );
        assert_eq!(last_custom_header.lock().as_str(), "secret-hdr");

        let custom_post = CustomMessageNotifyConfig {
            enabled: true,
            name: "HookPost".into(),
            url: format!("{}custom-post", base),
            method: "POST".into(),
            body_template: r#"{"title":"{{title}}","body":"{{content}}"}"#.into(),
            headers: hdrs,
        };
        let post_msg = dispatcher
            .send_custom_notify(&custom_post, "Say \"Hi\"", "Line1\nLine2")
            .await
            .unwrap();
        assert_eq!(post_msg, "HookPost 推送成功");
        let parsed_post: serde_json::Value =
            serde_json::from_str(last_post_body.lock().as_str()).unwrap();
        assert_eq!(parsed_post["title"], "Say \"Hi\"");
        assert_eq!(parsed_post["body"], "Line1\nLine2");

        handle.abort();
    }
}
