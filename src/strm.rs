use crate::models::{CloudLinkType, StrmMode, SyncTask};
use anyhow::Result;
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Characters to percent-encode inside each URL path segment (`#`, `?`, `%`, space, etc.)
const PATH_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'[')
    .add(b']');

/// Full encode set for CloudDrive2 `/static/.../False/%2F...` where even `/` is `%2F`
const CD2_FULL_ENCODE_SET: &AsciiSet = &PATH_SEGMENT_ENCODE_SET
    .add(b'/')
    .add(b':')
    .add(b'@')
    .add(b'&')
    .add(b'=')
    .add(b'+')
    .add(b'$')
    .add(b',')
    .add(b';');

pub fn parse_ext_set(raw: &str) -> HashSet<String> {
    raw.replace('；', ";")
        .split([';', ',', ' '])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.starts_with('.') {
                s
            } else {
                format!(".{}", s)
            }
        })
        .collect()
}

pub fn parse_keywords(raw: &str) -> Vec<String> {
    raw.replace('；', ";")
        .split(';')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn file_ext_lower(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_default()
}

/// Checks if a relative path belongs to a Blu-ray BDMV/VIDEO_TS raw disc fragment folder
pub fn is_bdmv_or_dvd_fragment(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/").to_uppercase();
    norm.contains("/BDMV/STREAM/")
        || norm.contains("/BDMV/CLIPINF/")
        || norm.contains("/BDMV/PLAYLIST/")
        || norm.contains("/BDMV/BACKUP/")
        || norm.starts_with("BDMV/STREAM/")
        || norm.contains("/VIDEO_TS/")
}

pub fn is_excluded_by_keywords(rel_path: &str, keywords: &[String]) -> bool {
    if keywords.is_empty() {
        return false;
    }
    let lower = rel_path.to_lowercase();
    keywords.iter().any(|kw| lower.contains(kw))
}

/// Encodes each `/`-separated path segment safely without encoding `/` itself
pub fn encode_url_path_preserving_slashes(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let leading = normalized.starts_with('/');
    let encoded_parts: Vec<String> = normalized
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|seg| utf8_percent_encode(seg, PATH_SEGMENT_ENCODE_SET).to_string())
        .collect();
    if leading {
        format!("/{}", encoded_parts.join("/"))
    } else {
        encoded_parts.join("/")
    }
}

/// Builds the exact `.strm` inner content for `local` or `cloud` (`cd2` / `alist` / `fastemby_redia` / `custom`)
pub fn build_strm_content(
    task: &SyncTask,
    full_cloud_or_source_path: &str,
    rel_path: &str,
) -> String {
    match task.strm_mode {
        StrmMode::Local => {
            let root = task.local_mount_root.trim_end_matches(['/', '\\']);
            let rel = rel_path.trim_start_matches(['/', '\\']);
            if root.contains('\\') {
                format!("{}\\{}", root, rel.replace('/', "\\"))
            } else {
                format!("{}/{}", root, rel.replace('\\', "/"))
            }
        }
        StrmMode::Cloud => {
            let mut target = full_cloud_or_source_path.replace('\\', "/");
            let strip = task.strm_strip_prefix.trim().replace('\\', "/");
            if !strip.is_empty() && target.starts_with(&strip) {
                target = target[strip.len()..].to_string();
            }
            if !target.starts_with('/') {
                target = format!("/{}", target);
            }

            let base = task.cloud_base_url.trim().trim_end_matches('/');
            let mut suffix = task.cloud_url_suffix.trim().replace('\\', "/");

            match task.cloud_link_type {
                CloudLinkType::Cd2 => {
                    // CD2 format: {base}/static/{http/ip:port}/False/%2Fpath%2Fto%2Ffile.mkv
                    if suffix.is_empty() {
                        let scheme_host = base.replacen("://", "/", 1);
                        suffix = format!("/static/{}/False/", scheme_host);
                    }
                    if !suffix.starts_with('/') {
                        suffix = format!("/{}", suffix);
                    }
                    if !suffix.ends_with('/') {
                        suffix.push('/');
                    }
                    let encoded = utf8_percent_encode(&target, CD2_FULL_ENCODE_SET).to_string();
                    format!("{}{}{}", base, suffix, encoded)
                }
                CloudLinkType::Alist => {
                    if suffix.is_empty() || suffix == "/d/" {
                        suffix = "/d".to_string();
                    } else {
                        suffix = suffix.trim_end_matches('/').to_string();
                        if !suffix.starts_with('/') {
                            suffix = format!("/{}", suffix);
                        }
                    }
                    let encoded = encode_url_path_preserving_slashes(&target);
                    format!("{}{}{}", base, suffix, encoded)
                }
                CloudLinkType::FastembyRedia => {
                    // e.g. http://ip:9025 + /api/v1/drive/gd_helper + /Series/S01E01.mkv
                    let clean_suffix = suffix.trim_end_matches('/');
                    let norm_suffix = if clean_suffix.is_empty() {
                        String::new()
                    } else if clean_suffix.starts_with('/') {
                        clean_suffix.to_string()
                    } else {
                        format!("/{}", clean_suffix)
                    };
                    let encoded = encode_url_path_preserving_slashes(&target);
                    format!("{}{}{}", base, norm_suffix, encoded)
                }
                CloudLinkType::Custom => {
                    let clean_suffix = suffix.trim_end_matches('/');
                    let norm_suffix = if clean_suffix.is_empty() {
                        String::new()
                    } else if clean_suffix.starts_with('/') {
                        clean_suffix.to_string()
                    } else {
                        format!("/{}", clean_suffix)
                    };
                    let encoded = encode_url_path_preserving_slashes(&target);
                    format!("{}{}{}", base, norm_suffix, encoded)
                }
            }
        }
    }
}

/// Maps `rel_path` (`孤独摇滚/Season 1/S01E01.mkv`) -> `<strm_output_dir>/孤独摇滚/Season 1/S01E01.strm`
pub fn target_strm_file_path(strm_output_dir: &Path, rel_path: &str) -> PathBuf {
    let mut out = strm_output_dir.to_path_buf();
    for seg in rel_path
        .replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty())
    {
        out.push(seg);
    }
    out.set_extension("strm");
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrmWriteOutcome {
    Created,
    Updated,
    Unchanged,
}

/// Idempotent atomic write: skips touching disk if `.strm` already has the exact same link!
pub fn write_strm_if_changed(
    strm_path: &Path,
    content: &str,
    force_overwrite: bool,
    dry_run: bool,
) -> Result<StrmWriteOutcome> {
    let existed = strm_path.exists();
    if existed && !force_overwrite {
        if let Ok(existing) = std::fs::read_to_string(strm_path) {
            if existing.trim() == content.trim() {
                return Ok(StrmWriteOutcome::Unchanged);
            }
        }
    }
    if !dry_run {
        if let Some(parent) = strm_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(strm_path, content.as_bytes())?;
    }
    Ok(if existed {
        StrmWriteOutcome::Updated
    } else {
        StrmWriteOutcome::Created
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::*;

    fn sample_task(mode: StrmMode, link_type: CloudLinkType) -> SyncTask {
        SyncTask {
            id: "t1".into(),
            name: "Anime".into(),
            enabled: true,
            drive_id: "d1".into(),
            cloud_monitor_path: "/pilipili".into(),
            cloud_monitor_folder_id: "d1".into(),
            local_mount_root: "/mnt/rclone/pilipili".into(),
            strm_output_dir: "/Media/Anime".into(),
            folder_mappings: Vec::new(),
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: mode,
            cloud_link_type: link_type,
            cloud_base_url: "http://192.168.1.10:5244".into(),
            cloud_url_suffix: "/d/".into(),
            strm_strip_prefix: "".into(),
            strm_exts: ".mkv;.mp4".into(),
            min_video_size_mb: 15,
            exclude_keywords: "sample;预告".into(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo;.jpg;.ass".into(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepUnlessCloudDeleted,
            upload_meta_whitelist: ".nfo;.jpg;.ass".into(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        }
    }

    #[test]
    fn test_alist_safe_url_encoding_handles_hash_and_question() {
        let task = sample_task(StrmMode::Cloud, CloudLinkType::Alist);
        let url = build_strm_content(
            &task,
            "/pilipili/工作细胞 #01?特别篇 100%/S01E01 [2160p].mkv",
            "工作细胞 #01?特别篇 100%/S01E01 [2160p].mkv",
        );
        assert_eq!(
            url,
            "http://192.168.1.10:5244/d/pilipili/%E5%B7%A5%E4%BD%9C%E7%BB%86%E8%83%9E%20%2301%3F%E7%89%B9%E5%88%AB%E7%AF%87%20100%25/S01E01%20%5B2160p%5D.mkv"
        );
    }

    #[test]
    fn test_cd2_full_percent_encoding_encodes_leading_slash() {
        let mut task = sample_task(StrmMode::Cloud, CloudLinkType::Cd2);
        task.cloud_base_url = "http://192.168.1.10:19798".into();
        task.cloud_url_suffix = String::new();
        let url = build_strm_content(&task, "/pilipili/凡人/E01.mkv", "凡人/E01.mkv");
        assert_eq!(
            url,
            "http://192.168.1.10:19798/static/http/192.168.1.10:19798/False/%2Fpilipili%2F%E5%87%A1%E4%BA%BA%2FE01.mkv"
        );
    }

    #[test]
    fn test_bdmv_fragment_detection() {
        assert!(is_bdmv_or_dvd_fragment(
            "孤独摇滚 Vol.1/BDMV/STREAM/00001.m2ts"
        ));
        assert!(!is_bdmv_or_dvd_fragment("孤独摇滚/Season 1/S01E01.mkv"));
    }
}
