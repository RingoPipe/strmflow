use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const OPENLIST_MASKED_SECRET: &str = "***";

fn default_pull_concurrency_mode() -> String {
    "auto".to_string()
}

fn default_provider_config_json() -> String {
    "{}".to_string()
}

fn default_openlist_root_path() -> String {
    "/".to_string()
}

fn default_openlist_qps_limit() -> f64 {
    1.0
}

fn default_openlist_jitter_min_ms() -> u64 {
    200
}

fn default_openlist_jitter_max_ms() -> u64 {
    600
}

fn default_openlist_per_page() -> usize {
    100
}

fn default_openlist_max_depth() -> usize {
    12
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudProviderType {
    #[default]
    GoogleDrive,
    #[serde(alias = "openlist")]
    OpenList,
}

impl CloudProviderType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GoogleDrive => "google_drive",
            Self::OpenList => "open_list",
        }
    }

    pub fn from_db_str(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("open_list") || trimmed.eq_ignore_ascii_case("openlist") {
            Self::OpenList
        } else {
            Self::GoogleDrive
        }
    }
}

impl fmt::Display for CloudProviderType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenListSourceConfig {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub token: String,
    #[serde(default = "default_openlist_root_path")]
    pub root_path: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_openlist_qps_limit")]
    pub qps_limit: f64,
    #[serde(default = "default_openlist_jitter_min_ms")]
    pub jitter_min_ms: u64,
    #[serde(default = "default_openlist_jitter_max_ms")]
    pub jitter_max_ms: u64,
    #[serde(default = "default_openlist_per_page")]
    pub per_page: usize,
    #[serde(default = "default_openlist_max_depth")]
    pub max_depth: usize,
    #[serde(default)]
    pub force_refresh: bool,
    #[serde(default)]
    pub prune_unchanged_dirs: bool,
}

impl Default for OpenListSourceConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            token: String::new(),
            root_path: default_openlist_root_path(),
            password: String::new(),
            qps_limit: default_openlist_qps_limit(),
            jitter_min_ms: default_openlist_jitter_min_ms(),
            jitter_max_ms: default_openlist_jitter_max_ms(),
            per_page: default_openlist_per_page(),
            max_depth: default_openlist_max_depth(),
            force_refresh: false,
            prune_unchanged_dirs: false,
        }
    }
}

impl fmt::Debug for OpenListSourceConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let token_disp = if self.token.trim().is_empty() {
            ""
        } else {
            OPENLIST_MASKED_SECRET
        };
        let password_disp = if self.password.trim().is_empty() {
            ""
        } else {
            OPENLIST_MASKED_SECRET
        };
        f.debug_struct("OpenListSourceConfig")
            .field("host", &self.host)
            .field("token", &token_disp)
            .field("root_path", &self.root_path)
            .field("password", &password_disp)
            .field("qps_limit", &self.qps_limit)
            .field("jitter_min_ms", &self.jitter_min_ms)
            .field("jitter_max_ms", &self.jitter_max_ms)
            .field("per_page", &self.per_page)
            .field("max_depth", &self.max_depth)
            .field("force_refresh", &self.force_refresh)
            .field("prune_unchanged_dirs", &self.prune_unchanged_dirs)
            .finish()
    }
}

impl OpenListSourceConfig {
    pub fn normalized_root_path(&self) -> String {
        normalize_openlist_remote_path(&self.root_path)
    }

    pub fn sanitized(&self) -> Self {
        let qps = if self.qps_limit.is_finite() && self.qps_limit > 0.0 {
            self.qps_limit.clamp(0.1, 20.0)
        } else {
            default_openlist_qps_limit()
        };
        let jmin = self.jitter_min_ms.min(30_000);
        let jmax = self.jitter_max_ms.max(jmin).min(60_000);
        Self {
            host: self.host.trim().trim_end_matches('/').to_string(),
            token: self.token.trim().to_string(),
            root_path: self.normalized_root_path(),
            password: self.password.clone(),
            qps_limit: qps,
            jitter_min_ms: jmin,
            jitter_max_ms: jmax,
            per_page: self.per_page.clamp(1, 500),
            max_depth: self.max_depth.clamp(1, 64),
            force_refresh: self.force_refresh,
            prune_unchanged_dirs: self.prune_unchanged_dirs,
        }
    }

    pub fn masked(&self) -> Self {
        let mut out = self.clone();
        if !out.token.trim().is_empty() {
            out.token = OPENLIST_MASKED_SECRET.to_string();
        }
        if !out.password.trim().is_empty() {
            out.password = OPENLIST_MASKED_SECRET.to_string();
        }
        out
    }

    /// Preserves stored secrets when the incoming update passes the masked sentinel `"***"`
    /// AND targets the exact same `(scheme, host, port)` origin as `existing`.
    pub fn merge_preserving_secrets(&self, existing: Option<&Self>) -> Self {
        let mut next = self.sanitized();
        let same_origin =
            existing.is_some_and(|prev| openlist_origin_matches(&next.host, &prev.host));
        if let Some(prev) = existing.filter(|_| same_origin) {
            if next.token == OPENLIST_MASKED_SECRET {
                next.token = prev.token.clone();
            }
            if next.password == OPENLIST_MASKED_SECRET {
                next.password = prev.password.clone();
            }
        } else {
            if next.token == OPENLIST_MASKED_SECRET {
                next.token.clear();
            }
            if next.password == OPENLIST_MASKED_SECRET {
                next.password.clear();
            }
        }
        next
    }

    pub fn redact_secrets_in(&self, raw: &str) -> String {
        let mut out = raw.to_string();
        let mut secrets = [self.token.trim(), self.password.trim()];
        secrets.sort_by_key(|a| std::cmp::Reverse(a.len()));
        for secret in secrets {
            if !secret.is_empty() {
                out = out.replace(secret, OPENLIST_MASKED_SECRET);
            }
        }
        out
    }
}

fn openlist_origin_matches(incoming: &str, existing: &str) -> bool {
    fn parse_origin(raw: &str) -> Option<(String, String, u16)> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return None;
        }
        let parsed = url::Url::parse(trimmed).ok()?;
        let scheme = parsed.scheme();
        if !matches!(scheme, "http" | "https") {
            return None;
        }
        let host = parsed.host_str()?.trim();
        if host.is_empty() {
            return None;
        }
        let port = parsed
            .port()
            .unwrap_or(if scheme == "https" { 443 } else { 80 });
        Some((scheme.to_string(), host.to_ascii_lowercase(), port))
    }
    match (parse_origin(incoming), parse_origin(existing)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

pub fn normalize_openlist_remote_path(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in replaced.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            parts.pop();
            continue;
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", parts.join("/"))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DriveRecord {
    pub drive_id: String,
    pub account_id: String,
    #[serde(default)]
    pub watch_account_id: String, // Optional dedicated account (e.g. non-expiring SA) for Push Watch & incremental sync; empty = fallback to account_id
    #[serde(default)]
    pub pool_id: String,
    #[serde(default = "default_pull_concurrency_mode")]
    pub pull_concurrency_mode: String, // "auto" | "manual"
    #[serde(default)]
    pub pull_concurrency: usize, // auto: 0 = uncalibrated, >0 = calibrated locked; manual: >=1 user stream count
    #[serde(default)]
    pub pull_stream_cap: usize, // 0 = use empirically recommended cap by carrier size & projects; >0 = user cap override
    #[serde(default)]
    pub pull_calibrated_at: Option<DateTime<Utc>>,
    pub drive_name: String,
    #[serde(default)]
    pub remark: String,
    pub is_team_drive: bool,
    pub start_page_token: String,
    pub watch_channel_id: String,
    pub watch_resource_id: String,
    pub watch_expiration: Option<i64>,
    pub total_nodes: i64,
    pub last_full_sync_at: Option<DateTime<Utc>>,
    pub last_inc_sync_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub provider_type: CloudProviderType,
    #[serde(default = "default_provider_config_json")]
    pub provider_config_json: String,
}

impl fmt::Debug for DriveRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted_provider_config = if self.is_openlist() {
            let trimmed = self.provider_config_json.trim();
            if trimmed.is_empty() || trimmed == "{}" {
                trimmed.to_string()
            } else if let Ok(cfg) = self.parse_openlist_config() {
                serde_json::to_string(&cfg.masked()).unwrap_or_else(|_| "[REDACTED]".to_string())
            } else {
                "[REDACTED]".to_string()
            }
        } else {
            self.provider_config_json.clone()
        };
        f.debug_struct("DriveRecord")
            .field("drive_id", &self.drive_id)
            .field("account_id", &self.account_id)
            .field("watch_account_id", &self.watch_account_id)
            .field("pool_id", &self.pool_id)
            .field("pull_concurrency_mode", &self.pull_concurrency_mode)
            .field("pull_concurrency", &self.pull_concurrency)
            .field("pull_stream_cap", &self.pull_stream_cap)
            .field("pull_calibrated_at", &self.pull_calibrated_at)
            .field("drive_name", &self.drive_name)
            .field("remark", &self.remark)
            .field("is_team_drive", &self.is_team_drive)
            .field("start_page_token", &self.start_page_token)
            .field("watch_channel_id", &self.watch_channel_id)
            .field("watch_resource_id", &self.watch_resource_id)
            .field("watch_expiration", &self.watch_expiration)
            .field("total_nodes", &self.total_nodes)
            .field("last_full_sync_at", &self.last_full_sync_at)
            .field("last_inc_sync_at", &self.last_inc_sync_at)
            .field("provider_type", &self.provider_type)
            .field("provider_config_json", &redacted_provider_config)
            .finish()
    }
}

impl DriveRecord {
    /// Returns the dedicated Watch/incremental account ID if configured, otherwise falls back to `account_id`.
    pub fn effective_watch_account_id(&self) -> &str {
        let w = self.watch_account_id.trim();
        if !w.is_empty() {
            w
        } else {
            self.account_id.as_str()
        }
    }

    pub fn is_openlist(&self) -> bool {
        self.provider_type == CloudProviderType::OpenList
    }

    pub fn parse_openlist_config(&self) -> anyhow::Result<OpenListSourceConfig> {
        let raw = self.provider_config_json.trim();
        if raw.is_empty() || raw == "{}" {
            return Ok(OpenListSourceConfig::default());
        }
        let cfg: OpenListSourceConfig = serde_json::from_str(raw)?;
        Ok(cfg.sanitized())
    }

    /// Returns a clone with provider secrets (`token`, `password`) masked for API responses.
    pub fn redacted_for_api(&self) -> Self {
        let mut cloned = self.clone();
        if cloned.is_openlist() {
            if let Ok(cfg) = cloned.parse_openlist_config() {
                if let Ok(masked_json) = serde_json::to_string(&cfg.masked()) {
                    cloned.provider_config_json = masked_json;
                }
            }
        }
        cloned
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudNode {
    pub id: String,
    pub drive_id: String,
    pub parent_id: String,
    pub name: String,
    pub mime_type: String,
    pub is_dir: bool,
    pub size: i64,
    pub md5_checksum: String,
    pub modified_time: i64,
    pub shortcut_target_id: String,
    pub shortcut_target_mime: String,
    pub trashed: bool,
}
