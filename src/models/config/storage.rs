use crate::models::sync::{CloudLinkType, StrmMode};
use crate::models::{
    default_max_meta_size_mb, default_meta_exts, default_strm_exts, default_true,
    default_upload_whitelist,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileManagerRoot {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrmDefaultsConfig {
    #[serde(default = "default_strm_root_dir")]
    pub default_strm_output_root: String,
    #[serde(default = "default_strm_mode_cloud")]
    pub default_strm_mode: StrmMode,
    #[serde(default = "default_link_cd2")]
    pub default_cloud_link_type: CloudLinkType,
    #[serde(default = "default_cd2_base_url")]
    pub default_cloud_base_url: String,
    #[serde(default)]
    pub default_cloud_url_suffix: String,
    #[serde(default = "crate::models::default_strm_exts")]
    pub default_strm_exts: String,
    #[serde(default = "crate::models::default_meta_exts")]
    pub default_meta_exts: String,
    #[serde(default = "crate::models::default_upload_whitelist")]
    pub default_upload_whitelist: String,
    #[serde(default = "default_exclude_kws")]
    pub default_exclude_keywords: String,
    #[serde(default = "default_min_size_10")]
    pub default_min_video_size_mb: u64,
    #[serde(default = "crate::models::default_max_meta_size_mb")]
    pub default_max_meta_size_mb: u64,
    #[serde(default = "crate::models::default_true")]
    pub default_oversized_meta_approval_enabled: bool,
    #[serde(default = "crate::models::default_true")]
    pub default_circuit_breaker_enabled: bool,
    #[serde(default = "crate::models::default_true")]
    pub auto_migrate_cross_task_moves: bool,
    #[serde(default = "default_cross_task_move_conflict_policy")]
    pub cross_task_move_conflict_policy: String,
    #[serde(default = "default_cross_drive_stash_ttl_minutes")]
    pub cross_drive_stash_ttl_minutes: u32,
    #[serde(default)]
    pub tmdb_api_key: String,
    #[serde(default)]
    pub clear_tmdb_api_key: bool,
    #[serde(default = "crate::models::default_true")]
    pub tmdb_use_google_proxy: bool,
    #[serde(default = "crate::models::default_true")]
    pub enable_bangumi_fallback: bool,
}

fn default_strm_root_dir() -> String {
    "./strm_output".to_string()
}
fn default_strm_mode_cloud() -> StrmMode {
    StrmMode::Cloud
}
fn default_link_cd2() -> CloudLinkType {
    CloudLinkType::Cd2
}
fn default_cd2_base_url() -> String {
    "http://127.0.0.1:19798".to_string()
}
fn default_exclude_kws() -> String {
    "sample;预告;@eaDir".to_string()
}
fn default_min_size_10() -> u64 {
    10
}
fn default_cross_task_move_conflict_policy() -> String {
    "skip_existing".to_string()
}
fn default_cross_drive_stash_ttl_minutes() -> u32 {
    15
}

impl Default for StrmDefaultsConfig {
    fn default() -> Self {
        Self {
            default_strm_output_root: default_strm_root_dir(),
            default_strm_mode: default_strm_mode_cloud(),
            default_cloud_link_type: default_link_cd2(),
            default_cloud_base_url: default_cd2_base_url(),
            default_cloud_url_suffix: String::new(),
            default_strm_exts: default_strm_exts(),
            default_meta_exts: default_meta_exts(),
            default_upload_whitelist: default_upload_whitelist(),
            default_exclude_keywords: default_exclude_kws(),
            default_min_video_size_mb: default_min_size_10(),
            default_max_meta_size_mb: default_max_meta_size_mb(),
            default_oversized_meta_approval_enabled: default_true(),
            default_circuit_breaker_enabled: default_true(),
            auto_migrate_cross_task_moves: default_true(),
            cross_task_move_conflict_policy: default_cross_task_move_conflict_policy(),
            cross_drive_stash_ttl_minutes: default_cross_drive_stash_ttl_minutes(),
            tmdb_api_key: String::new(),
            clear_tmdb_api_key: false,
            tmdb_use_google_proxy: default_true(),
            enable_bangumi_fallback: default_true(),
        }
    }
}

pub fn resolve_effective_tmdb_api_key(cfg: &super::AppConfig) -> &str {
    let global = cfg.strm_defaults.tmdb_api_key.trim();
    if !global.is_empty() {
        return global;
    }
    cfg.telegram.tmdb_api_key.trim()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudStatusRule {
    pub id: String,
    pub name: String,
    #[serde(default = "crate::models::default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub sign_file: String,
    #[serde(default)]
    pub sign_file_url: String,
}
