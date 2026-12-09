use crate::models::{CloudLinkType, StrmMode, SyncTask};
use anyhow::{anyhow, bail, Result};
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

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

fn resolve_with_existing_ancestor(path: &Path) -> Result<PathBuf> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut suffix = Vec::new();
    let mut cur = abs.as_path();
    loop {
        if cur.exists() {
            let mut resolved = std::fs::canonicalize(cur)?;
            for comp in suffix.into_iter().rev() {
                resolved.push(comp);
            }
            return Ok(resolved);
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                suffix.push(name.to_os_string());
                cur = parent;
            }
            _ => return Ok(abs),
        }
    }
}

fn verify_path_contained_in_root(
    base: &Path,
    resolved_base: &Path,
    candidate: &Path,
) -> Result<()> {
    if !candidate.starts_with(base) || candidate == base {
        bail!(
            "path '{}' escapes root '{}'",
            candidate.display(),
            base.display()
        );
    }

    if let Ok(meta) = std::fs::symlink_metadata(candidate) {
        if meta.file_type().is_symlink() {
            let canon = std::fs::canonicalize(candidate).map_err(|e| {
                anyhow!(
                    "path '{}' traverses unresolvable symlink: {}",
                    candidate.display(),
                    e
                )
            })?;
            if !canon.starts_with(resolved_base) || canon == resolved_base {
                bail!(
                    "symlink '{}' escapes root '{}'",
                    candidate.display(),
                    base.display()
                );
            }
        }
    }

    let resolved_candidate = resolve_with_existing_ancestor(candidate)?;
    if !resolved_candidate.starts_with(resolved_base) || resolved_candidate == resolved_base {
        bail!(
            "resolved path '{}' escapes root '{}'",
            candidate.display(),
            base.display()
        );
    }
    Ok(())
}

/// Safely joins a relative path under `base`, rejecting traversal (`..`), current-dir (`.`),
/// absolute/root/prefix components, NUL bytes, and symlink escapes.
pub fn safe_join_under_root(base: &Path, rel: &str) -> Result<PathBuf> {
    if rel.contains('\0') {
        bail!("relative path contains NUL byte");
    }
    if rel.starts_with('/') || rel.starts_with('\\') {
        bail!("relative path must not be absolute: '{}'", rel);
    }
    for comp in Path::new(rel).components() {
        match comp {
            Component::Prefix(_) => bail!("relative path contains prefix component: '{}'", rel),
            Component::RootDir => bail!("relative path contains root component: '{}'", rel),
            Component::ParentDir => {
                bail!("relative path contains parent traversal '..': '{}'", rel)
            }
            Component::CurDir => bail!("relative path contains current-dir '.': '{}'", rel),
            Component::Normal(_) => {}
        }
    }

    let normalized = rel.replace('\\', "/");
    let mut segments: Vec<&str> = Vec::new();
    for seg in normalized.split('/').filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." {
            bail!("relative path contains unsafe segment '{}': '{}'", seg, rel);
        }
        for comp in Path::new(seg).components() {
            match comp {
                Component::Normal(_) => {}
                _ => bail!(
                    "relative path contains invalid component '{}': '{}'",
                    seg,
                    rel
                ),
            }
        }
        segments.push(seg);
    }

    if segments.is_empty() {
        bail!("relative path is empty");
    }

    let resolved_base = resolve_with_existing_ancestor(base)?;
    let mut out = base.to_path_buf();
    for seg in segments {
        out.push(seg);
        if let Ok(meta) = std::fs::symlink_metadata(&out) {
            if meta.file_type().is_symlink() {
                let canon = std::fs::canonicalize(&out).map_err(|e| {
                    anyhow!(
                        "path '{}' traverses unresolvable symlink: {}",
                        out.display(),
                        e
                    )
                })?;
                if !canon.starts_with(&resolved_base) || canon == resolved_base {
                    bail!(
                        "symlink '{}' escapes root '{}'",
                        out.display(),
                        base.display()
                    );
                }
            } else {
                let canon = std::fs::canonicalize(&out)?;
                if !canon.starts_with(&resolved_base) || canon == resolved_base {
                    bail!(
                        "resolved path '{}' escapes root '{}'",
                        out.display(),
                        base.display()
                    );
                }
            }
        }
    }

    verify_path_contained_in_root(base, &resolved_base, &out)?;
    Ok(out)
}

/// Maps `rel_path` (`孤独摇滚/Season 1/S01E01.mkv`) -> `<strm_output_dir>/孤独摇滚/Season 1/S01E01.strm`
pub fn target_strm_file_path(strm_output_dir: &Path, rel_path: &str) -> Result<PathBuf> {
    let mut out = safe_join_under_root(strm_output_dir, rel_path)?;
    out.set_extension("strm");
    let resolved_base = resolve_with_existing_ancestor(strm_output_dir)?;
    verify_path_contained_in_root(strm_output_dir, &resolved_base, &out)?;
    Ok(out)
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

/// Async wrapper around [`write_strm_if_changed`] that offloads synchronous disk I/O
/// onto Tokio's blocking thread pool.
pub async fn write_strm_if_changed_async(
    strm_path: PathBuf,
    content: String,
    force_overwrite: bool,
    dry_run: bool,
) -> Result<StrmWriteOutcome> {
    tokio::task::spawn_blocking(move || {
        write_strm_if_changed(&strm_path, &content, force_overwrite, dry_run)
    })
    .await
    .map_err(|e| anyhow!("STRM 异步写入任务异常: {}", e))?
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

    #[test]
    fn test_safe_join_under_root_and_target_strm_reject_traversal_inputs() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("strm_out").join("sub");
        std::fs::create_dir_all(&base).unwrap();

        let bad_inputs = [
            r"..\canary.mkv",
            "../canary.mkv",
            "..",
            ".",
            "a/../../b.mkv",
            "a/./b.mkv",
            "/etc/passwd",
            r"\windows\system32",
            "good/bad\0name.mkv",
            "",
        ];
        for bad in bad_inputs {
            assert!(
                safe_join_under_root(&base, bad).is_err(),
                "safe_join_under_root must reject '{}'",
                bad
            );
            assert!(
                target_strm_file_path(&base, bad).is_err(),
                "target_strm_file_path must reject '{}'",
                bad
            );
        }

        // Valid nested Unicode path stays strictly contained
        let valid = target_strm_file_path(&base, "孤独摇滚/Season 1/S01E01.mkv").unwrap();
        assert_eq!(
            valid,
            base.join("孤独摇滚").join("Season 1").join("S01E01.strm")
        );
        assert!(valid.starts_with(&base));
    }

    #[cfg(unix)]
    #[test]
    fn test_safe_join_under_root_blocks_symlink_escapes() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("strm_out").join("sub");
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        // 1) Directory symlink pointing outside root
        let evil_dir = base.join("escape_dir");
        symlink(&outside, &evil_dir).unwrap();
        assert!(safe_join_under_root(&base, "escape_dir/canary.mkv").is_err());
        assert!(target_strm_file_path(&base, "escape_dir/canary.mkv").is_err());

        // 2) Dangling symlink pointing outside root
        let dangling = base.join("dangling_link");
        symlink(outside.join("nonexistent"), &dangling).unwrap();
        assert!(safe_join_under_root(&base, "dangling_link/canary.mkv").is_err());

        // 3) Pre-existing .strm file symlink pointing outside root
        let outside_file = outside.join("target.strm");
        std::fs::write(&outside_file, "secret").unwrap();
        let evil_strm = base.join("movie.strm");
        symlink(&outside_file, &evil_strm).unwrap();
        assert!(target_strm_file_path(&base, "movie.mkv").is_err());
    }

    #[tokio::test]
    async fn test_write_strm_if_changed_async_matches_sync_behavior() {
        let tmp = tempfile::tempdir().unwrap();
        let strm_path = tmp.path().join("Show").join("S01E01.strm");

        // Dry run create does not touch disk
        let dry = write_strm_if_changed_async(
            strm_path.clone(),
            "http://example.com/e01.mkv".to_string(),
            false,
            true,
        )
        .await
        .unwrap();
        assert_eq!(dry, StrmWriteOutcome::Created);
        assert!(!strm_path.exists());

        // Real create writes file
        let created = write_strm_if_changed_async(
            strm_path.clone(),
            "http://example.com/e01.mkv".to_string(),
            false,
            false,
        )
        .await
        .unwrap();
        assert_eq!(created, StrmWriteOutcome::Created);
        assert_eq!(
            std::fs::read_to_string(&strm_path).unwrap(),
            "http://example.com/e01.mkv"
        );

        // Identical content without force_overwrite -> Unchanged
        let unchanged = write_strm_if_changed_async(
            strm_path.clone(),
            "http://example.com/e01.mkv".to_string(),
            false,
            false,
        )
        .await
        .unwrap();
        assert_eq!(unchanged, StrmWriteOutcome::Unchanged);

        // Identical content with force_overwrite -> Updated
        let forced = write_strm_if_changed_async(
            strm_path.clone(),
            "http://example.com/e01.mkv".to_string(),
            true,
            false,
        )
        .await
        .unwrap();
        assert_eq!(forced, StrmWriteOutcome::Updated);

        // Changed content -> Updated
        let updated = write_strm_if_changed_async(
            strm_path.clone(),
            "http://example.com/e01-v2.mkv".to_string(),
            false,
            false,
        )
        .await
        .unwrap();
        assert_eq!(updated, StrmWriteOutcome::Updated);
        assert_eq!(
            std::fs::read_to_string(&strm_path).unwrap(),
            "http://example.com/e01-v2.mkv"
        );
    }
}
