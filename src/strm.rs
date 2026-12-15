use crate::filemanager::{
    is_protected_system_path, is_protected_system_path_lexical, strip_trailing_separators,
    ACCESS_DENIED_PREFIX,
};
use crate::models::{CloudLinkType, StrmMode, SyncTask};
use crate::path_utils::{canonicalize_clean, strip_windows_verbatim_prefix};
use anyhow::{anyhow, bail, Result};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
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

/// Percent-encoding strategy used by a Cloud STRM protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudUrlEncodeMode {
    /// Full percent-encoding including `/` as `%2F` (CloudDrive2).
    Cd2Full,
    /// Per-segment percent-encoding preserving `/` separators.
    PathSegments,
}

/// Shared formatter and parser for Cloud `.strm` URLs across all [`CloudLinkType`] modes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudUrlCodec {
    pub base_url: String,
    pub intermediate_prefix: String,
    pub encode_mode: CloudUrlEncodeMode,
}

impl CloudUrlCodec {
    pub fn new(link_type: CloudLinkType, base_url: &str, url_suffix: &str) -> Self {
        let base = base_url.trim().trim_end_matches('/').to_string();
        let mut suffix = url_suffix.trim().replace('\\', "/");

        let (intermediate_prefix, encode_mode) = match link_type {
            CloudLinkType::Cd2 => {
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
                (suffix, CloudUrlEncodeMode::Cd2Full)
            }
            CloudLinkType::Alist => {
                if suffix.is_empty() || suffix == "/d/" {
                    suffix = "/d".to_string();
                } else {
                    suffix = suffix.trim_end_matches('/').to_string();
                    if !suffix.is_empty() && !suffix.starts_with('/') {
                        suffix = format!("/{}", suffix);
                    }
                }
                (suffix, CloudUrlEncodeMode::PathSegments)
            }
            CloudLinkType::FastembyRedia | CloudLinkType::Custom => {
                let clean_suffix = suffix.trim_end_matches('/');
                let norm_suffix = if clean_suffix.is_empty() {
                    String::new()
                } else if clean_suffix.starts_with('/') {
                    clean_suffix.to_string()
                } else {
                    format!("/{}", clean_suffix)
                };
                (norm_suffix, CloudUrlEncodeMode::PathSegments)
            }
        };

        Self {
            base_url: base,
            intermediate_prefix,
            encode_mode,
        }
    }

    pub fn from_task(task: &SyncTask) -> Self {
        Self::new(
            task.cloud_link_type,
            &task.cloud_base_url,
            &task.cloud_url_suffix,
        )
    }

    /// Formats a normalized cloud target path (with or without leading `/`) into a Cloud `.strm` URL.
    pub fn format_url(&self, target_path: &str) -> String {
        let mut target = target_path.replace('\\', "/");
        if !target.starts_with('/') {
            target = format!("/{}", target);
        }
        let encoded = match self.encode_mode {
            CloudUrlEncodeMode::Cd2Full => {
                utf8_percent_encode(&target, CD2_FULL_ENCODE_SET).to_string()
            }
            CloudUrlEncodeMode::PathSegments => encode_url_path_preserving_slashes(&target),
        };
        format!("{}{}{}", self.base_url, self.intermediate_prefix, encoded)
    }

    /// Parses a pasted Cloud `.strm` URL back into its decoded, leading-`/` cloud path.
    /// Strips query (`?`) and fragment (`#`) tails before matching `intermediate_prefix`.
    pub fn parse_cloud_path(&self, raw_url: &str) -> Option<String> {
        if self.base_url.is_empty() {
            return None;
        }
        let after_base = raw_url.strip_prefix(self.base_url.as_str())?;
        if !after_base.is_empty()
            && !after_base.starts_with('/')
            && !after_base.starts_with('?')
            && !after_base.starts_with('#')
        {
            return None;
        }
        let path_only = match after_base.split_once(['?', '#']) {
            Some((p, _)) => p,
            None => after_base,
        };
        let encoded_rel = if self.intermediate_prefix.is_empty() {
            path_only
        } else if self.intermediate_prefix.ends_with('/') {
            if path_only == self.intermediate_prefix.trim_end_matches('/') {
                ""
            } else {
                path_only.strip_prefix(self.intermediate_prefix.as_str())?
            }
        } else {
            let rest = path_only.strip_prefix(self.intermediate_prefix.as_str())?;
            if !rest.is_empty() && !rest.starts_with('/') {
                return None;
            }
            rest
        };

        let decoded = percent_decode_str(encoded_rel).decode_utf8_lossy();
        let trimmed = decoded.replace('\\', "/");
        let trimmed = trimmed.trim_matches('/');
        if trimmed.is_empty() {
            Some("/".to_string())
        } else {
            Some(format!("/{}", trimmed))
        }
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
            CloudUrlCodec::from_task(task).format_url(&target)
        }
    }
}

fn lexical_normalize_path(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Prefix(pref) => out.push(pref.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !p.is_absolute() {
                    out.push("..");
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    out
}

#[cfg(any(test, windows, target_os = "macos"))]
fn component_eq_case_insensitive(
    a: Component<'_>,
    b: Component<'_>,
    strip_trailing_dots_spaces: bool,
) -> bool {
    match (a, b) {
        (Component::RootDir, Component::RootDir)
        | (Component::CurDir, Component::CurDir)
        | (Component::ParentDir, Component::ParentDir) => true,
        (Component::Prefix(pa), Component::Prefix(pb)) => {
            pa.as_os_str().to_string_lossy().to_lowercase()
                == pb.as_os_str().to_string_lossy().to_lowercase()
        }
        (Component::Normal(na), Component::Normal(nb)) => {
            let sa = na.to_string_lossy();
            let sb = nb.to_string_lossy();
            let (ta, tb) = if strip_trailing_dots_spaces {
                (
                    sa.trim_end_matches(['.', ' ']),
                    sb.trim_end_matches(['.', ' ']),
                )
            } else {
                (sa.as_ref(), sb.as_ref())
            };
            ta.to_lowercase() == tb.to_lowercase()
        }
        _ => false,
    }
}

#[cfg(any(test, windows, target_os = "macos"))]
fn path_eq_or_starts_with_case_insensitive(
    candidate: &Path,
    prefix: &Path,
    strip_trailing_dots_spaces: bool,
) -> bool {
    if prefix.as_os_str().is_empty() {
        return candidate.as_os_str().is_empty();
    }
    let mut cand_comps = candidate.components();
    for pref_comp in prefix.components() {
        let Some(cand_comp) = cand_comps.next() else {
            return false;
        };
        if !component_eq_case_insensitive(cand_comp, pref_comp, strip_trailing_dots_spaces) {
            return false;
        }
    }
    true
}

fn path_eq_or_starts_with(candidate: &Path, prefix: &Path) -> bool {
    #[cfg(windows)]
    {
        path_eq_or_starts_with_case_insensitive(candidate, prefix, true)
    }
    #[cfg(target_os = "macos")]
    {
        path_eq_or_starts_with_case_insensitive(candidate, prefix, false)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        candidate == prefix || candidate.starts_with(prefix)
    }
}

fn resolve_with_existing_ancestor(path: &Path) -> Result<PathBuf> {
    let clean = strip_windows_verbatim_prefix(path);
    let abs_raw = if clean.is_absolute() {
        clean
    } else {
        strip_windows_verbatim_prefix(&std::env::current_dir()?).join(clean)
    };
    let stripped_raw = strip_trailing_separators(&abs_raw);
    if std::fs::symlink_metadata(&stripped_raw).is_ok() {
        return canonicalize_clean(&stripped_raw).map_err(|e| {
            anyhow!(
                "{}符号链接或路径 '{}' 无法解析: {}",
                ACCESS_DENIED_PREFIX,
                path.display(),
                e
            )
        });
    }

    let abs = lexical_normalize_path(&stripped_raw);
    let mut suffix = Vec::new();
    let mut cur = abs.as_path();
    loop {
        let cur_stripped = strip_trailing_separators(cur);
        if std::fs::symlink_metadata(&cur_stripped).is_ok() {
            let mut resolved = canonicalize_clean(&cur_stripped).map_err(|e| {
                anyhow!(
                    "{}祖先路径或符号链接 '{}' 无法解析: {}",
                    ACCESS_DENIED_PREFIX,
                    cur_stripped.display(),
                    e
                )
            })?;
            for comp in suffix.into_iter().rev() {
                resolved.push(comp);
            }
            return Ok(resolved);
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) if parent != cur => {
                suffix.push(name.to_os_string());
                cur = parent;
            }
            _ => return Ok(abs),
        }
    }
}

fn validate_and_split_rel<'a>(raw: &'a str, normalized: &'a str) -> Result<Vec<&'a str>> {
    if raw.contains('\0') {
        bail!("relative path contains NUL byte");
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        bail!("relative path must not be absolute: '{}'", raw);
    }
    for comp in Path::new(raw).components() {
        match comp {
            Component::Prefix(_) => bail!("relative path contains prefix component: '{}'", raw),
            Component::RootDir => bail!("relative path contains root component: '{}'", raw),
            Component::ParentDir => {
                bail!("relative path contains parent traversal '..': '{}'", raw)
            }
            Component::CurDir => bail!("relative path contains current-dir '.': '{}'", raw),
            Component::Normal(_) => {}
        }
    }

    let mut segments: Vec<&'a str> = Vec::new();
    for seg in normalized.split('/').filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." {
            bail!("relative path contains unsafe segment '{}': '{}'", seg, raw);
        }
        for comp in Path::new(seg).components() {
            match comp {
                Component::Normal(_) => {}
                _ => bail!(
                    "relative path contains invalid component '{}': '{}'",
                    seg,
                    raw
                ),
            }
        }
        segments.push(seg);
    }

    if segments.is_empty() {
        bail!("relative path is empty");
    }
    Ok(segments)
}

/// Batch-scoped path validator anchored to a single root directory.
///
/// Resolves `base` once at creation via `canonicalize_clean`, caches verified non-symlink
/// parent directories for the lifetime of a single sync or transfer batch, and performs
/// single-pass lexical + symlink-confinement checks on each candidate path.
#[derive(Debug, Clone)]
pub struct ScopedRootValidator {
    base: PathBuf,
    resolved_base: PathBuf,
    allowed_roots: Option<Vec<PathBuf>>,
    data_dir: Option<PathBuf>,
    resolved_data_dir: Option<PathBuf>,
    verified_dirs: HashSet<PathBuf>,
}

impl ScopedRootValidator {
    /// Creates a validator rooted at `base` without `allowed_roots` or `data_dir` guards.
    pub fn new(base: &Path) -> Result<Self> {
        Self::with_guards(base, None, None)
    }

    /// Creates a validator rooted at `base` with optional `allowed_roots` and `data_dir` guards,
    /// verifying root containment once at creation time.
    pub fn with_guards(
        base: &Path,
        allowed_roots: Option<Vec<PathBuf>>,
        data_dir: Option<PathBuf>,
    ) -> Result<Self> {
        let raw_clean_base = strip_windows_verbatim_prefix(base);
        if allowed_roots.is_some() && is_protected_system_path(&raw_clean_base) {
            bail!(
                "{}禁止访问受保护的系统路径 '{}'",
                ACCESS_DENIED_PREFIX,
                base.display()
            );
        }
        let resolved_base = resolve_with_existing_ancestor(&raw_clean_base)?;
        let clean_base = lexical_normalize_path(&raw_clean_base);
        let normalized_allowed_roots = allowed_roots.map(|roots| {
            roots
                .into_iter()
                .map(|r| lexical_normalize_path(&strip_windows_verbatim_prefix(&r)))
                .collect::<Vec<_>>()
        });
        let clean_data_dir =
            data_dir.map(|dd| lexical_normalize_path(&strip_windows_verbatim_prefix(&dd)));
        let resolved_data_dir = clean_data_dir
            .as_deref()
            .and_then(|dd| resolve_with_existing_ancestor(dd).ok());

        let validator = Self {
            base: clean_base,
            resolved_base,
            allowed_roots: normalized_allowed_roots,
            data_dir: clean_data_dir,
            resolved_data_dir,
            verified_dirs: HashSet::new(),
        };
        validator.check_guards(&validator.resolved_base, &validator.base, true)?;
        Ok(validator)
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn resolved_base(&self) -> &Path {
        &self.resolved_base
    }

    /// Returns the number of verified non-symlink parent directories currently cached.
    pub fn verified_dir_count(&self) -> usize {
        self.verified_dirs.len()
    }

    fn is_in_data_dir(&self, resolved: &Path) -> bool {
        let clean_p = lexical_normalize_path(&strip_windows_verbatim_prefix(resolved));
        if let Some(ref dd) = self.data_dir {
            if path_eq_or_starts_with(&clean_p, dd) {
                return true;
            }
        }
        if let Some(ref canon_dd) = self.resolved_data_dir {
            if path_eq_or_starts_with(&clean_p, canon_dd) {
                return true;
            }
        }
        false
    }

    fn check_guards(
        &self,
        resolved: &Path,
        display_path: &Path,
        check_fs_protected: bool,
    ) -> Result<()> {
        if self.allowed_roots.is_some() {
            let protected = if check_fs_protected {
                is_protected_system_path(resolved)
            } else {
                is_protected_system_path_lexical(resolved)
            };
            if protected {
                bail!(
                    "{}禁止访问受保护的系统路径 '{}'",
                    ACCESS_DENIED_PREFIX,
                    display_path.display()
                );
            }
        }
        if self.is_in_data_dir(resolved) {
            bail!(
                "{}禁止访问应用数据目录 '{}'",
                ACCESS_DENIED_PREFIX,
                display_path.display()
            );
        }
        if let Some(ref roots) = self.allowed_roots {
            if !roots
                .iter()
                .any(|root| path_eq_or_starts_with(resolved, root))
            {
                bail!(
                    "{}路径 '{}' 不在允许的本地根目录范围内",
                    ACCESS_DENIED_PREFIX,
                    display_path.display()
                );
            }
        }
        Ok(())
    }

    fn validate_segments(&mut self, parent_segments: &[&str], leaf: &OsStr) -> Result<PathBuf> {
        let mut parent_path = self.base.clone();
        let mut traversed_symlink = false;
        let mut resolved_parent: Option<PathBuf> = None;

        if !parent_segments.is_empty() {
            for seg in parent_segments {
                parent_path.push(seg);
            }
            if !self.verified_dirs.contains(&parent_path) {
                let mut cur = self.base.clone();
                let mut cur_resolved = self.resolved_base.clone();
                let mut missing = false;
                for seg in parent_segments {
                    cur.push(seg);
                    if missing {
                        cur_resolved.push(seg);
                        continue;
                    }
                    if !traversed_symlink && self.verified_dirs.contains(&cur) {
                        cur_resolved.push(seg);
                        continue;
                    }
                    match std::fs::symlink_metadata(&cur) {
                        Ok(meta) => {
                            if meta.file_type().is_symlink() {
                                traversed_symlink = true;
                                let canon = canonicalize_clean(&cur).map_err(|e| {
                                    anyhow!(
                                        "path '{}' traverses unresolvable symlink: {}",
                                        cur.display(),
                                        e
                                    )
                                })?;
                                if !canon.starts_with(&self.resolved_base)
                                    || canon == self.resolved_base
                                {
                                    bail!(
                                        "symlink '{}' escapes root '{}'",
                                        cur.display(),
                                        self.base.display()
                                    );
                                }
                                self.check_guards(&canon, &cur, true)?;
                                if self.allowed_roots.is_some() && !canon.is_dir() {
                                    bail!("父路径 '{}' 不是目录", canon.display());
                                }
                                cur_resolved = canon;
                            } else if meta.is_dir() {
                                if traversed_symlink {
                                    let canon = canonicalize_clean(&cur)?;
                                    if !canon.starts_with(&self.resolved_base)
                                        || canon == self.resolved_base
                                    {
                                        bail!(
                                            "resolved path '{}' escapes root '{}'",
                                            cur.display(),
                                            self.base.display()
                                        );
                                    }
                                    self.check_guards(&canon, &cur, true)?;
                                    cur_resolved = canon;
                                } else if cfg!(windows) && self.data_dir.is_some() {
                                    let canon = canonicalize_clean(&cur)?;
                                    self.check_guards(&canon, &cur, false)?;
                                    let expected = cur_resolved.join(seg);
                                    let matches_expected =
                                        path_eq_or_starts_with(&canon, &expected)
                                            && path_eq_or_starts_with(&expected, &canon);
                                    cur_resolved = canon;
                                    if matches_expected {
                                        self.verified_dirs.insert(cur.clone());
                                    }
                                } else {
                                    cur_resolved.push(seg);
                                    self.check_guards(&cur_resolved, &cur, false)?;
                                    self.verified_dirs.insert(cur.clone());
                                }
                            } else {
                                if traversed_symlink {
                                    let canon = canonicalize_clean(&cur)?;
                                    if !canon.starts_with(&self.resolved_base)
                                        || canon == self.resolved_base
                                    {
                                        bail!(
                                            "resolved path '{}' escapes root '{}'",
                                            cur.display(),
                                            self.base.display()
                                        );
                                    }
                                    self.check_guards(&canon, &cur, true)?;
                                    cur_resolved = canon;
                                } else {
                                    cur_resolved.push(seg);
                                    self.check_guards(&cur_resolved, &cur, false)?;
                                }
                                if self.allowed_roots.is_some() {
                                    bail!("父路径 '{}' 不是目录", cur_resolved.display());
                                }
                                missing = true;
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
                            if self.allowed_roots.is_some() {
                                bail!("父路径 '{}' 不是目录", cur.display());
                            }
                            cur_resolved.push(seg);
                            missing = true;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            cur_resolved.push(seg);
                            missing = true;
                        }
                        Err(e) => {
                            return Err(anyhow!(
                                "failed to inspect path '{}': {}",
                                cur.display(),
                                e
                            ));
                        }
                    }
                }
                resolved_parent = Some(cur_resolved);
            }
        }

        let mut candidate = parent_path;
        candidate.push(leaf);
        if !candidate.starts_with(&self.base) || candidate == self.base {
            bail!(
                "path '{}' escapes root '{}'",
                candidate.display(),
                self.base.display()
            );
        }

        // Always inspect the final leaf path and never cache leaf files or symlinks.
        match std::fs::symlink_metadata(&candidate) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let canon = canonicalize_clean(&candidate).map_err(|e| {
                        anyhow!(
                            "path '{}' traverses unresolvable symlink: {}",
                            candidate.display(),
                            e
                        )
                    })?;
                    if !canon.starts_with(&self.resolved_base) || canon == self.resolved_base {
                        bail!(
                            "symlink '{}' escapes root '{}'",
                            candidate.display(),
                            self.base.display()
                        );
                    }
                    self.check_guards(&canon, &candidate, true)?;
                } else if traversed_symlink {
                    let canon = canonicalize_clean(&candidate)?;
                    if !canon.starts_with(&self.resolved_base) || canon == self.resolved_base {
                        bail!(
                            "resolved path '{}' escapes root '{}'",
                            candidate.display(),
                            self.base.display()
                        );
                    }
                    self.check_guards(&canon, &candidate, true)?;
                } else if cfg!(windows) && self.data_dir.is_some() && meta.is_dir() {
                    let canon = canonicalize_clean(&candidate)?;
                    self.check_guards(&canon, &candidate, false)?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
                if self.allowed_roots.is_some() {
                    bail!("父路径 '{}' 不是目录", candidate.display());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(anyhow!(
                    "failed to inspect path '{}': {}",
                    candidate.display(),
                    e
                ));
            }
        }

        if self.data_dir.is_some() || traversed_symlink {
            let mut resolved_candidate = match resolved_parent {
                Some(rp) => rp,
                None => {
                    let mut rp = self.resolved_base.clone();
                    for seg in parent_segments {
                        rp.push(seg);
                    }
                    rp
                }
            };
            resolved_candidate.push(leaf);
            self.check_guards(&resolved_candidate, &candidate, false)?;
        }

        Ok(candidate)
    }

    /// Safely joins a relative path under `base`, rejecting traversal, root/prefix components,
    /// NUL bytes, symlink escapes, and any configured `allowed_roots`/`data_dir` violations.
    pub fn safe_join(&mut self, rel: &str) -> Result<PathBuf> {
        let normalized: Cow<'_, str> = if rel.contains('\\') {
            Cow::Owned(rel.replace('\\', "/"))
        } else {
            Cow::Borrowed(rel)
        };
        let segments = validate_and_split_rel(rel, &normalized)?;
        let (leaf, parent_segments) = segments
            .split_last()
            .ok_or_else(|| anyhow!("relative path is empty"))?;
        self.validate_segments(parent_segments, OsStr::new(leaf))
    }

    /// Computes the target `.strm` filename lexically before touching the filesystem, then
    /// validates parent directories and the final `.strm` leaf in a single pass.
    pub fn target_strm_path(&mut self, rel_path: &str) -> Result<PathBuf> {
        let normalized: Cow<'_, str> = if rel_path.contains('\\') {
            Cow::Owned(rel_path.replace('\\', "/"))
        } else {
            Cow::Borrowed(rel_path)
        };
        let segments = validate_and_split_rel(rel_path, &normalized)?;
        let (last_seg, parent_segments) = segments
            .split_last()
            .ok_or_else(|| anyhow!("relative path is empty"))?;
        let mut strm_leaf = PathBuf::from(last_seg);
        strm_leaf.set_extension("strm");
        self.validate_segments(parent_segments, strm_leaf.as_os_str())
    }
}

/// Safely joins a relative path under `base`, rejecting traversal (`..`), current-dir (`.`),
/// absolute/root/prefix components, NUL bytes, and symlink escapes.
pub fn safe_join_under_root(base: &Path, rel: &str) -> Result<PathBuf> {
    ScopedRootValidator::new(base)?.safe_join(rel)
}

/// Maps `rel_path` (`孤独摇滚/Season 1/S01E01.mkv`) -> `<strm_output_dir>/孤独摇滚/Season 1/S01E01.strm`
pub fn target_strm_file_path(strm_output_dir: &Path, rel_path: &str) -> Result<PathBuf> {
    ScopedRootValidator::new(strm_output_dir)?.target_strm_path(rel_path)
}

/// Async wrapper around [`safe_join_under_root`] that offloads filesystem checks onto
/// Tokio's blocking thread pool.
pub async fn safe_join_under_root_async(base: PathBuf, rel: String) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || safe_join_under_root(&base, &rel))
        .await
        .map_err(|e| anyhow!("安全路径拼接任务异常: {}", e))?
}

/// Async wrapper around [`target_strm_file_path`] that offloads filesystem checks onto
/// Tokio's blocking thread pool.
pub async fn target_strm_file_path_async(
    strm_output_dir: PathBuf,
    rel_path: String,
) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || target_strm_file_path(&strm_output_dir, &rel_path))
        .await
        .map_err(|e| anyhow!("STRM 目标路径校验任务异常: {}", e))?
}

/// Batch-validates `(strm_output_dir, rel_path)` pairs on Tokio's blocking thread pool,
/// reusing one [`ScopedRootValidator`] per distinct root directory within the batch.
pub async fn validate_target_strm_paths_batch_async(
    items: Vec<(PathBuf, String)>,
) -> Result<Vec<Result<PathBuf>>> {
    tokio::task::spawn_blocking(move || {
        let mut validators: HashMap<PathBuf, Result<ScopedRootValidator, String>> = HashMap::new();
        let mut results = Vec::with_capacity(items.len());
        for (root, rel) in items {
            let entry = validators
                .entry(root.clone())
                .or_insert_with(|| ScopedRootValidator::new(&root).map_err(|e| e.to_string()));
            match entry {
                Ok(validator) => results.push(validator.target_strm_path(&rel)),
                Err(msg) => results.push(Err(anyhow!("{}", msg))),
            }
        }
        results
    })
    .await
    .map_err(|e| anyhow!("批量 STRM 路径校验任务异常: {}", e))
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
