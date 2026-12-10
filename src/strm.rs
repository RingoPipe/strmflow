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

/// Idempotent atomic write: skips touching disk if `.strm` already has the exact same link.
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
#[path = "unit_tests/strm.rs"]
mod tests;
