use super::blocking::{check_blocking_fs_cancelled, run_blocking_fs, BlockingFsTier};
use crate::engine::SyncCoordinator;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;
use walkdir::WalkDir;

pub fn validate_single_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        bail!("文件名 '{}' 不合法（不能包含路径分隔符或为空）", name);
    }
    Ok(trimmed.to_string())
}

pub const ACCESS_DENIED_PREFIX: &str = "访问被拒绝：";

pub fn is_access_denied_error(msg: &str) -> bool {
    msg.starts_with(ACCESS_DENIED_PREFIX)
}

const PROTECTED_UNIX_ROOTS: &[&str] = &[
    "/bin",
    "/boot",
    "/dev",
    "/etc",
    "/lib",
    "/lib64",
    "/proc",
    "/root",
    "/run",
    "/sbin",
    "/sys",
    "/usr",
    "/var",
    #[cfg(target_os = "macos")]
    "/System",
    #[cfg(target_os = "macos")]
    "/Library",
];

#[cfg(any(test, target_os = "macos"))]
const ALLOWED_MACOS_VAR_SUBTREE_ROOTS: &[&str] = &["/var/folders", "/private/var/folders"];

#[cfg(any(test, target_os = "macos"))]
fn is_allowed_macos_temp_path(candidate: &Path) -> bool {
    ALLOWED_MACOS_VAR_SUBTREE_ROOTS.iter().any(|allowed| {
        crate::path_utils::path_eq_or_starts_with_case_insensitive(
            candidate,
            Path::new(allowed),
            false,
        )
    })
}

static PROTECTED_UNIX_ROOT_PATHS: OnceLock<Vec<PathBuf>> = OnceLock::new();

fn protected_unix_root_paths() -> &'static [PathBuf] {
    PROTECTED_UNIX_ROOT_PATHS
        .get_or_init(|| {
            let mut roots: Vec<PathBuf> = Vec::with_capacity(PROTECTED_UNIX_ROOTS.len() * 2);
            for sys in PROTECTED_UNIX_ROOTS {
                let sys_p = PathBuf::from(sys);
                if !roots.iter().any(|existing| path_eq(existing, &sys_p)) {
                    roots.push(sys_p.clone());
                }
                if let Ok(canon_sys) = canonicalize_clean(&sys_p) {
                    if !roots.iter().any(|existing| path_eq(existing, &canon_sys)) {
                        roots.push(canon_sys);
                    }
                }
            }
            roots
        })
        .as_slice()
}

const PROTECTED_WINDOWS_TOP_DIRS: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "system volume information",
    "$recycle.bin",
];

fn lexical_normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Prefix(pref) => out.push(pref.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    // Only push `..` for relative paths when we can't pop further
                    if !p.is_absolute() {
                        out.push("..");
                    }
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    out
}

pub use crate::path_utils::{
    canonicalize_clean, strip_windows_verbatim_prefix, strip_windows_verbatim_prefix_str,
};
use crate::path_utils::{path_eq, path_eq_or_starts_with, path_strictly_within};

pub fn path_to_display_slash(p: &Path) -> String {
    strip_windows_verbatim_prefix_str(&p.to_string_lossy()).replace('\\', "/")
}

fn is_windows_drive_root_str(trimmed: &str) -> bool {
    trimmed.len() == 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
}

fn is_protected_windows_path_str(display_slash: &str) -> bool {
    let trimmed = display_slash.trim();
    if trimmed.is_empty() {
        return true;
    }

    // Drive-letter paths: bare drive (`C:`), drive-relative (`C:foo`), drive root (`C:/`),
    // and protected Windows system directories (`C:/Windows/...`, `C:/Program Files/...`, etc.).
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &trimmed[2..];
        if rest.is_empty() || !rest.starts_with('/') {
            return true;
        }
        let mut segs: Vec<&str> = Vec::new();
        for seg in rest.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    segs.pop();
                }
                other => segs.push(other),
            }
        }
        let Some(first) = segs.first() else {
            return true;
        };
        let first_lower = first.trim_end_matches(['.', ' ']).to_ascii_lowercase();
        return PROTECTED_WINDOWS_TOP_DIRS.contains(&first_lower.as_str());
    }

    // UNC paths (`\\server`, `\\server\share`, `//server/share`, `\\?\UNC\server\share`):
    // block host and share roots while allowing subdirectories inside a share.
    if trimmed.starts_with("//") && !trimmed.starts_with("///") {
        let rest = &trimmed[2..];
        let mut segs: Vec<&str> = Vec::new();
        for seg in rest.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    segs.pop();
                }
                other => segs.push(other),
            }
        }
        if segs.len() <= 2 {
            return true;
        }
    }

    false
}

fn resolve_best_effort_canonical(p: &Path) -> PathBuf {
    let clean_p = strip_windows_verbatim_prefix(p);
    if let Ok(canon) = canonicalize_clean(&clean_p) {
        return canon;
    }
    let norm = lexical_normalize(&clean_p);
    let mut suffix: Vec<OsString> = Vec::new();
    let mut cur = norm.as_path();
    while !cur.as_os_str().is_empty() {
        if let Ok(canon) = canonicalize_clean(cur) {
            let mut full = canon;
            for seg in suffix.into_iter().rev() {
                full.push(seg);
            }
            return full;
        }
        let Some(fname) = cur.file_name() else {
            break;
        };
        suffix.push(fname.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    norm
}

pub fn is_protected_system_path_lexical(p: &Path) -> bool {
    let s = path_to_display_slash(p);
    let norm_str = s.trim().trim_end_matches('/');
    if norm_str.is_empty() || norm_str == "/" {
        return true;
    }
    if is_protected_windows_path_str(&s) {
        return true;
    }

    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    let cs = path_to_display_slash(&lex);
    let ctrim = cs.trim().trim_end_matches('/');
    if ctrim.is_empty() || ctrim == "/" {
        return true;
    }
    if is_protected_windows_path_str(&cs) {
        return true;
    }
    #[cfg(target_os = "macos")]
    if is_allowed_macos_temp_path(&lex) {
        return false;
    }
    PROTECTED_UNIX_ROOTS
        .iter()
        .any(|sys| path_eq_or_starts_with(&lex, Path::new(sys)))
}

fn is_protected_candidate_path(candidate: &Path) -> bool {
    let cs = path_to_display_slash(candidate);
    let ctrim = cs.trim().trim_end_matches('/');
    if ctrim.is_empty() || ctrim == "/" {
        return true;
    }
    if is_protected_windows_path_str(&cs) {
        return true;
    }
    #[cfg(target_os = "macos")]
    if is_allowed_macos_temp_path(candidate) {
        return false;
    }
    protected_unix_root_paths()
        .iter()
        .any(|sys_p| path_eq_or_starts_with(candidate, sys_p))
}

fn is_protected_canonical_path(p: &Path) -> bool {
    let s = path_to_display_slash(p);
    let norm_str = s.trim().trim_end_matches('/');
    if norm_str.is_empty() || norm_str == "/" {
        return true;
    }
    if is_protected_windows_path_str(&s) {
        return true;
    }
    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    is_protected_candidate_path(&lex)
}

pub fn is_protected_system_path(p: &Path) -> bool {
    let s = path_to_display_slash(p);
    let norm_str = s.trim().trim_end_matches('/');
    if norm_str.is_empty() || norm_str == "/" {
        return true;
    }
    if is_protected_windows_path_str(&s) {
        return true;
    }

    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    let canon = resolve_best_effort_canonical(&clean_p);

    is_protected_candidate_path(&lex) || is_protected_candidate_path(&canon)
}

fn is_in_data_dir_lexical(data_dir: Option<&Path>, p: &Path) -> bool {
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = lexical_normalize(&strip_windows_verbatim_prefix(p));
    let clean_dd = lexical_normalize(&strip_windows_verbatim_prefix(data_dir));
    !clean_dd.as_os_str().is_empty() && path_eq_or_starts_with(&clean_p, &clean_dd)
}

fn is_in_data_dir_path(data_dir: Option<&Path>, p: &Path) -> bool {
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = lexical_normalize(&strip_windows_verbatim_prefix(p));
    let clean_dd = lexical_normalize(&strip_windows_verbatim_prefix(data_dir));
    if !clean_dd.as_os_str().is_empty() && path_eq_or_starts_with(&clean_p, &clean_dd) {
        return true;
    }
    if let Ok(canon_dd) = canonicalize_clean(&clean_dd) {
        if path_eq_or_starts_with(&clean_p, &canon_dd) {
            return true;
        }
    }
    false
}

fn is_ancestor_of_data_dir_path(data_dir: Option<&Path>, p: &Path) -> bool {
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = lexical_normalize(&strip_trailing_separators(&strip_windows_verbatim_prefix(
        p,
    )));
    if clean_p.as_os_str().is_empty() {
        return false;
    }
    let clean_dd = lexical_normalize(&strip_trailing_separators(&strip_windows_verbatim_prefix(
        data_dir,
    )));
    if clean_dd.as_os_str().is_empty() {
        return false;
    }
    let canon_p = resolve_best_effort_canonical(&clean_p);
    let canon_dd = resolve_best_effort_canonical(&clean_dd);

    for dd_cand in [&clean_dd, &canon_dd] {
        for p_cand in [&clean_p, &canon_p] {
            if !p_cand.as_os_str().is_empty() && path_strictly_within(dd_cand, p_cand) {
                return true;
            }
        }
    }
    false
}

fn overlaps_data_dir_path(data_dir: Option<&Path>, p: &Path) -> bool {
    if is_in_data_dir_path(data_dir, p) || is_ancestor_of_data_dir_path(data_dir, p) {
        return true;
    }
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = lexical_normalize(&strip_trailing_separators(&strip_windows_verbatim_prefix(
        p,
    )));
    if clean_p.as_os_str().is_empty() {
        return false;
    }
    let clean_dd = lexical_normalize(&strip_trailing_separators(&strip_windows_verbatim_prefix(
        data_dir,
    )));
    if clean_dd.as_os_str().is_empty() {
        return false;
    }
    let canon_p = resolve_best_effort_canonical(&clean_p);
    let canon_dd = resolve_best_effort_canonical(&clean_dd);

    for dd_cand in [&clean_dd, &canon_dd] {
        if path_eq_or_starts_with(&canon_p, dd_cand) {
            return true;
        }
    }
    false
}

fn overlaps_data_dir(coord: &SyncCoordinator, p: &Path) -> bool {
    overlaps_data_dir_path(coord.db.data_dir(), p)
}

pub fn is_in_data_dir(coord: &SyncCoordinator, p: &Path) -> bool {
    is_in_data_dir_path(coord.db.data_dir(), p)
}

pub fn has_operator_allowed_local_roots(coord: &SyncCoordinator) -> bool {
    coord
        .allowed_local_roots
        .iter()
        .any(|p| !p.to_string_lossy().trim().is_empty())
}

fn resolve_operator_allowed_local_bases_for_policy(
    data_dir: Option<&Path>,
    allowed_local_roots: &[PathBuf],
) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = Vec::new();
    for raw in allowed_local_roots {
        let raw_s = raw.to_string_lossy();
        let trimmed = raw_s.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(canon) = canonicalize_clean(Path::new(trimmed)) else {
            continue;
        };
        if !canon.is_dir() {
            continue;
        }
        if is_protected_system_path(&canon) || overlaps_data_dir_path(data_dir, &canon) {
            continue;
        }
        if !bases.iter().any(|existing| path_eq(existing, &canon)) {
            bases.push(canon);
        }
    }
    bases
}

pub fn resolve_operator_allowed_local_bases(coord: &SyncCoordinator) -> Vec<PathBuf> {
    resolve_operator_allowed_local_bases_for_policy(coord.db.data_dir(), &coord.allowed_local_roots)
}

fn resolve_nonexistent_path_from_ancestor_inner(
    trimmed: &str,
    require_ancestor_dir: bool,
) -> Result<(PathBuf, PathBuf)> {
    let stripped = strip_trailing_separators(Path::new(trimmed));
    let path = stripped.as_path();
    let mut suffix: Vec<OsString> = Vec::new();
    let mut cur = path;
    loop {
        if std::fs::symlink_metadata(crate::path_utils::to_windows_io_path(cur)).is_ok() {
            break;
        }
        let Some(fname) = cur.file_name() else {
            bail!(
                "{}路径 '{}' 包含非法遍历或不在允许的本地根目录范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        };
        suffix.push(fname.to_os_string());
        let Some(parent) = cur.parent() else {
            bail!(
                "{}路径 '{}' 不在允许的本地根目录范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        };
        if parent == cur || parent.as_os_str().is_empty() {
            bail!(
                "{}路径 '{}' 不在允许的本地根目录范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        cur = parent;
    }

    // Reject any `..`, root, or prefix components in the non-existent suffix
    let rel_suffix = path.strip_prefix(cur).map_err(|_| {
        anyhow!(
            "{}路径 '{}' 包含非法遍历组件",
            ACCESS_DENIED_PREFIX,
            trimmed
        )
    })?;
    for comp in rel_suffix.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!(
                    "{}路径 '{}' 包含禁止的父目录遍历组件",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
        }
    }

    let canon_ancestor = canonicalize_clean(cur).map_err(|_| {
        anyhow!(
            "{}祖先目录不可访问或符号链接无效: '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        )
    })?;
    if require_ancestor_dir && !canon_ancestor.is_dir() {
        bail!(
            "父路径 '{}' 不是目录",
            path_to_display_slash(&canon_ancestor)
        );
    }

    let mut resolved = canon_ancestor.clone();
    for seg in suffix.into_iter().rev() {
        resolved.push(seg);
    }
    Ok((canon_ancestor, resolved))
}

fn resolve_nonexistent_path_from_ancestor(trimmed: &str) -> Result<(PathBuf, PathBuf)> {
    resolve_nonexistent_path_from_ancestor_inner(trimmed, true)
}

/// Strips trailing path separators (`/` and `\`) and trailing `/.` / `\.` segments
/// while preserving filesystem roots (`/` and Windows drive roots like `C:\`, `C:/`, `\\?\C:\`).
/// This prevents POSIX `lstat()` (`std::fs::symlink_metadata`) from dereferencing a symlinked
/// directory when a trailing slash is present (e.g. `/allowed/link_in/`).
pub fn strip_trailing_separators(p: &Path) -> PathBuf {
    let Some(s) = p.to_str() else {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let bytes = p.as_os_str().as_bytes();
            let trimmed = match bytes.iter().rposition(|&b| b != b'/') {
                Some(last_non_slash) => &bytes[..=last_non_slash],
                None if !bytes.is_empty() => &bytes[..1],
                None => bytes,
            };
            return PathBuf::from(std::ffi::OsStr::from_bytes(trimmed));
        }
        #[cfg(not(unix))]
        {
            return p.to_path_buf();
        }
    };
    if s.is_empty() {
        return PathBuf::new();
    }
    let mut cur = s;
    loop {
        let next = cur.trim_end_matches(['/', '\\']);
        if let Some(without_dot) = next.strip_suffix("/.").or_else(|| next.strip_suffix(r"\.")) {
            if !without_dot.is_empty() {
                cur = without_dot;
                continue;
            }
        }
        cur = next;
        break;
    }
    if cur.is_empty() {
        // Path was all separators (e.g. "/" or "///" or "\")
        let first = if s.starts_with('\\') { "\\" } else { "/" };
        return PathBuf::from(first);
    }
    // Preserve Windows drive root like "C:\", "C:/", "\\?\C:\"
    if is_windows_drive_root_str(cur)
        || cur
            .strip_prefix(r"\\?\")
            .or_else(|| cur.strip_prefix("//?/"))
            .is_some_and(is_windows_drive_root_str)
    {
        if let Some(rest) = s.get(cur.len()..) {
            if rest.starts_with('\\') {
                return PathBuf::from(format!(r"{}\", cur));
            }
            if rest.starts_with('/') {
                return PathBuf::from(format!("{}/", cur));
            }
        }
        return PathBuf::from(cur);
    }
    PathBuf::from(cur)
}

/// Returns `true` if `p` itself is a symlink, safely stripping trailing separators
/// so POSIX `lstat()` does not follow a trailing `/` on symlinked directories.
pub fn is_direct_symlink(p: &Path) -> bool {
    let stripped = strip_trailing_separators(p);
    std::fs::symlink_metadata(crate::path_utils::to_windows_io_path(&stripped))
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Returns the canonical path of the default `./logs` directory relative to the
/// process working directory (e.g. `/app/logs` in Docker).
fn default_log_dir_canonical() -> Option<PathBuf> {
    let default_raw = crate::models::LoggingConfig::default().log_dir;
    let default_rel = Path::new(default_raw.trim());
    let cwd = std::env::current_dir().ok()?;
    let canon_cwd = canonicalize_clean(&cwd).ok()?;
    let mut resolved = canon_cwd;
    for comp in default_rel.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => resolved.push(seg),
            _ => return None,
        }
    }
    Some(resolved)
}

/// Validates a configured local root (for `POST /api/fm/roots`, `PUT /api/config`,
/// `POST/PUT /api/tasks`, and `collect_allowed_local_roots`).
/// Always blocks protected system paths and `--data-dir`. When `STRMFLOW_ALLOWED_LOCAL_ROOTS`
/// is explicitly configured, also requires the path (or its nearest existing ancestor + target
/// when `require_existing` is false) to fall within the operator allowlist.
pub fn validate_configured_local_root(
    coord: &SyncCoordinator,
    raw_path: &str,
    require_existing: bool,
) -> Result<PathBuf> {
    validate_local_root_inner(coord, raw_path, require_existing, None)
}

fn validate_local_root_inner(
    coord: &SyncCoordinator,
    raw_path: &str,
    require_existing: bool,
    extra_allowed_exact: Option<&Path>,
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let path = Path::new(trimmed);
    if is_protected_system_path(path) {
        bail!(
            "{}禁止将受保护的系统目录 '{}' 配置为本地根目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    let operator_restricted = has_operator_allowed_local_roots(coord);
    let operator_bases = if operator_restricted {
        resolve_operator_allowed_local_bases(coord)
    } else {
        Vec::new()
    };

    let stripped = strip_trailing_separators(path);
    if std::fs::symlink_metadata(crate::path_utils::to_windows_io_path(&stripped)).is_ok() {
        let canon = canonicalize_clean(&stripped)
            .map_err(|_| anyhow!("{}无法解析目录 '{}'", ACCESS_DENIED_PREFIX, trimmed))?;
        if !crate::path_utils::to_windows_io_path(&canon).is_dir() {
            bail!("目录 '{}' 不是文件夹", trimmed);
        }
        if is_protected_system_path(&canon) {
            bail!(
                "{}禁止将受保护的系统目录 '{}' 配置为本地根目录",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        if overlaps_data_dir(coord, path) || overlaps_data_dir(coord, &canon) {
            bail!(
                "{}禁止将应用数据目录或其祖先目录 '{}' 配置为本地根目录",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        let allowed_by_extra = extra_allowed_exact.is_some_and(|extra| path_eq(&canon, extra));
        if operator_restricted
            && !allowed_by_extra
            && (operator_bases.is_empty()
                || !operator_bases
                    .iter()
                    .any(|base| path_eq_or_starts_with(&canon, base)))
        {
            bail!(
                "{}目录 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        return Ok(canon);
    }

    if require_existing {
        bail!("目录 '{}' 不存在或不是文件夹", trimmed);
    }

    let (canon_ancestor, resolved) = resolve_nonexistent_path_from_ancestor(trimmed)?;
    if is_protected_system_path(&resolved) {
        bail!(
            "{}禁止将受保护的系统目录 '{}' 配置为本地根目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if is_in_data_dir(coord, &canon_ancestor)
        || overlaps_data_dir(coord, path)
        || overlaps_data_dir(coord, &resolved)
    {
        bail!(
            "{}禁止将应用数据目录或其祖先目录 '{}' 配置为本地根目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    let allowed_by_extra = extra_allowed_exact.is_some_and(|extra| path_eq(&resolved, extra));
    if operator_restricted
        && !allowed_by_extra
        && (operator_bases.is_empty()
            || !operator_bases.iter().any(|base| {
                path_eq_or_starts_with(&canon_ancestor, base)
                    && path_eq_or_starts_with(&resolved, base)
            }))
    {
        bail!(
            "{}目录 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(resolved)
}

/// Validates a configured `logging.log_dir` path against protected system paths,
/// `--data-dir`, direct symlinks (including trailing-slash symlinks), and operator
/// `STRMFLOW_ALLOWED_LOCAL_ROOTS`, while explicitly permitting the canonical default
/// `./logs` directory so self-hosted / Docker deployments work out of the box when
/// `STRMFLOW_ALLOWED_LOCAL_ROOTS` is set.
pub fn validate_log_dir(coord: &SyncCoordinator, raw_path: &str) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}日志目录不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let path = Path::new(trimmed);
    if is_direct_symlink(path) {
        bail!(
            "{}禁止将符号链接 '{}' 配置为日志目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    let default_log_dir = default_log_dir_canonical();
    validate_local_root_inner(coord, trimmed, false, default_log_dir.as_deref())
}

/// Snapshot of the mount `sign_file` confinement policy that can be safely moved
/// into `tokio::task::spawn_blocking` without holding references to `SyncCoordinator`.
#[derive(Clone, Debug)]
pub struct MountSignFilePolicy {
    pub data_dir: Option<PathBuf>,
    pub raw_data_dir: Option<PathBuf>,
    pub allowed_local_roots: Vec<PathBuf>,
}

impl MountSignFilePolicy {
    pub fn from_coordinator(coord: &SyncCoordinator) -> Self {
        Self {
            data_dir: coord.db.data_dir().map(Path::to_path_buf),
            raw_data_dir: coord.db.raw_data_dir().map(Path::to_path_buf),
            allowed_local_roots: coord.allowed_local_roots.clone(),
        }
    }

    pub fn has_operator_restrictions(&self) -> bool {
        self.allowed_local_roots
            .iter()
            .any(|p| !p.to_string_lossy().trim().is_empty())
    }
}

fn has_parent_dir_component(trimmed: &str) -> bool {
    let normalized = trimmed.replace('\\', "/");
    Path::new(trimmed)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
        || Path::new(&normalized)
            .components()
            .any(|c| matches!(c, Component::ParentDir))
}

/// Purely lexical mount `sign_file` policy check (zero filesystem I/O).
/// Always rejects empty/control characters, `..` traversal, protected system paths,
/// and `--data-dir` paths so it is safe to run on Tokio worker threads even when
/// FUSE mounts are stalled.
pub fn validate_mount_sign_file_lexical(
    policy: &MountSignFilePolicy,
    raw_path: &str,
) -> Result<()> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
        bail!("{}标志文件路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    if has_parent_dir_component(trimmed) {
        bail!(
            "{}标志文件路径 '{}' 包含禁止的父目录遍历组件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    let path = Path::new(trimmed);
    if is_protected_system_path_lexical(path) {
        bail!(
            "{}禁止将受保护的系统路径 '{}' 用作挂载标志文件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if is_in_data_dir_lexical(policy.data_dir.as_deref(), path)
        || is_in_data_dir_lexical(policy.raw_data_dir.as_deref(), path)
    {
        bail!(
            "{}禁止将应用数据目录路径 '{}' 用作挂载标志文件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(())
}

/// Full filesystem validation for a mount-check `sign_file`, aligned with
/// `validate_configured_local_root` / `validate_log_dir`:
/// - Always blocks protected system paths, `--data-dir`, `..` traversal, and escaping/dangling symlinks
///   (including trailing-slash symlinks on Unix).
/// - Enforces `STRMFLOW_ALLOWED_LOCAL_ROOTS` (`policy.allowed_local_roots`) when configured.
/// - Allows non-system, non-data-dir paths when `STRMFLOW_ALLOWED_LOCAL_ROOTS` is unset.
/// - Permits non-existent target files within the allowed policy so downstream mount probes
///   report dropped-mount status (HTTP 400).
///
/// NOTE: Performs synchronous filesystem metadata/canonicalization calls; async callers
/// should execute this inside `spawn_blocking` (e.g. via `IntegrationDispatcher::check_mount_rule_with_policy`).
pub fn validate_mount_sign_file_with_policy(
    policy: &MountSignFilePolicy,
    raw_path: &str,
) -> Result<PathBuf> {
    validate_mount_sign_file_lexical(policy, raw_path)?;
    let trimmed = raw_path.trim();
    let path = Path::new(trimmed);

    let operator_restricted = policy.has_operator_restrictions();
    let operator_bases = if operator_restricted {
        resolve_operator_allowed_local_bases_for_policy(
            policy.data_dir.as_deref(),
            &policy.allowed_local_roots,
        )
    } else {
        Vec::new()
    };

    let stripped = strip_trailing_separators(path);
    if std::fs::symlink_metadata(crate::path_utils::to_windows_io_path(&stripped)).is_ok() {
        let canon = canonicalize_clean(&stripped).map_err(|_| {
            anyhow!(
                "{}符号链接 '{}' 指向无效或越界目标",
                ACCESS_DENIED_PREFIX,
                trimmed
            )
        })?;
        if is_protected_system_path(&canon) {
            bail!(
                "{}禁止将受保护的系统路径 '{}' 用作挂载标志文件",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        if is_in_data_dir_path(policy.data_dir.as_deref(), &canon) {
            bail!(
                "{}禁止将应用数据目录路径 '{}' 用作挂载标志文件",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        if operator_restricted
            && (operator_bases.is_empty()
                || !operator_bases
                    .iter()
                    .any(|base| path_eq_or_starts_with(&canon, base)))
        {
            bail!(
                "{}标志文件路径 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        return Ok(canon);
    }

    let (canon_ancestor, resolved) = resolve_nonexistent_path_from_ancestor_inner(trimmed, false)?;
    if is_protected_system_path(&resolved) {
        bail!(
            "{}禁止将受保护的系统路径 '{}' 用作挂载标志文件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if is_in_data_dir_path(policy.data_dir.as_deref(), &canon_ancestor)
        || is_in_data_dir_path(policy.data_dir.as_deref(), &resolved)
    {
        bail!(
            "{}禁止将应用数据目录路径 '{}' 用作挂载标志文件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if operator_restricted
        && (operator_bases.is_empty()
            || !operator_bases.iter().any(|base| {
                path_eq_or_starts_with(&canon_ancestor, base)
                    && path_eq_or_starts_with(&resolved, base)
            }))
    {
        bail!(
            "{}标志文件路径 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(resolved)
}

#[allow(dead_code)]
pub fn validate_mount_sign_file(coord: &SyncCoordinator, raw_path: &str) -> Result<PathBuf> {
    let policy = MountSignFilePolicy::from_coordinator(coord);
    validate_mount_sign_file_with_policy(&policy, raw_path)
}

pub async fn collect_allowed_local_roots(coord: &SyncCoordinator) -> Result<Vec<PathBuf>> {
    let cfg = coord.db.load_config()?;
    let tasks = coord.db.list_tasks().await?;
    let coord_c = coord.clone();

    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "收集允许本地根目录",
        move || -> Result<Vec<PathBuf>> {
            let mut candidates: Vec<String> = Vec::new();
            for r in &cfg.file_manager_roots {
                if !r.path.trim().is_empty() {
                    candidates.push(r.path.trim().to_string());
                }
            }
            if Path::new("/Media").exists() {
                candidates.push("/Media".to_string());
            }
            for t in &tasks {
                if !t.strm_output_dir.trim().is_empty() {
                    candidates.push(t.strm_output_dir.trim().to_string());
                }
                if !t.local_mount_root.trim().is_empty() {
                    candidates.push(t.local_mount_root.trim().to_string());
                }
            }
            if !cfg.strm_defaults.default_strm_output_root.trim().is_empty() {
                candidates.push(
                    cfg.strm_defaults
                        .default_strm_output_root
                        .trim()
                        .to_string(),
                );
            }

            let mut roots: Vec<PathBuf> = Vec::new();
            let mut seen: HashSet<PathBuf> = HashSet::new();
            for raw in candidates {
                let Ok(resolved) = validate_configured_local_root(&coord_c, &raw, false) else {
                    continue;
                };
                if seen.insert(resolved.clone()) {
                    roots.push(resolved);
                }
            }
            Ok(roots)
        },
    )
    .await
}

pub async fn init_local_root(coord: &SyncCoordinator, raw_path: &str) -> Result<String> {
    let trimmed = raw_path.trim().to_string();
    if trimmed.is_empty() {
        bail!("目录路径不能为空");
    }
    let coord_c = coord.clone();
    let trimmed_c = trimmed.clone();
    let resolved = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "校验初始化根目录",
        move || validate_configured_local_root(&coord_c, &trimmed_c, false),
    )
    .await?;
    let allowed = collect_allowed_local_roots(coord).await?;
    if !allowed.iter().any(|root| path_eq(root, &resolved)) {
        bail!(
            "{}仅允许初始化已配置的本地根目录: '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    crate::path_utils::create_dir_all_inheriting_perms_async(&resolved).await?;
    Ok(path_to_display_slash(&resolved))
}

#[derive(Debug, Clone)]
pub(super) struct LocalConfinementContext {
    allowed_roots: Vec<PathBuf>,
    data_dir_candidates: Vec<PathBuf>,
}

impl LocalConfinementContext {
    pub(super) fn new(data_dir: Option<&Path>, allowed_roots: Vec<PathBuf>) -> Self {
        let mut data_dir_candidates = Vec::new();
        if let Some(dd) = data_dir {
            let clean_dd = lexical_normalize(&strip_windows_verbatim_prefix(dd));
            if !clean_dd.as_os_str().is_empty() {
                if let Ok(canon_dd) = canonicalize_clean(&clean_dd) {
                    if !path_eq(&canon_dd, &clean_dd) {
                        data_dir_candidates.push(canon_dd);
                    }
                }
                data_dir_candidates.push(clean_dd);
            }
        }
        Self {
            allowed_roots,
            data_dir_candidates,
        }
    }

    pub(super) fn is_canonical_path_allowed(&self, canonical_path: &Path) -> bool {
        if is_protected_canonical_path(canonical_path) {
            return false;
        }
        let clean_p = lexical_normalize(&strip_windows_verbatim_prefix(canonical_path));
        !self
            .data_dir_candidates
            .iter()
            .any(|dd| path_eq_or_starts_with(&clean_p, dd))
            && self
                .allowed_roots
                .iter()
                .any(|root| path_eq_or_starts_with(&clean_p, root))
    }

    pub(super) fn check_symlink_target(&self, p: &Path) -> Result<PathBuf> {
        let canon = canonicalize_clean(p).map_err(|_| {
            anyhow!(
                "{}拒绝跟随无效或越界符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            )
        })?;
        if !self.is_canonical_path_allowed(&canon) {
            bail!(
                "{}拒绝跟随指向允许根目录之外的符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            );
        }
        Ok(canon)
    }
}

pub(super) fn is_path_within_allowed_roots_for_data_dir(
    data_dir: Option<&Path>,
    canonical_path: &Path,
    allowed_roots: &[PathBuf],
) -> bool {
    !is_protected_system_path(canonical_path)
        && !is_in_data_dir_path(data_dir, canonical_path)
        && allowed_roots
            .iter()
            .any(|root| path_eq_or_starts_with(canonical_path, root))
}

pub(super) fn is_path_within_allowed_roots(
    coord: &SyncCoordinator,
    canonical_path: &Path,
    allowed_roots: &[PathBuf],
) -> bool {
    is_path_within_allowed_roots_for_data_dir(coord.db.data_dir(), canonical_path, allowed_roots)
}

pub(super) fn resolve_allowed_existing_path_with_roots_for_data_dir(
    data_dir: Option<&Path>,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let stripped = strip_trailing_separators(Path::new(trimmed));
    let canon = match canonicalize_clean(&stripped) {
        Ok(c) => c,
        Err(_) => {
            if std::fs::symlink_metadata(crate::path_utils::to_windows_io_path(&stripped)).is_ok() {
                bail!(
                    "{}符号链接 '{}' 指向无效或越界目标",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
            // Check whether the non-existent path would even fall inside an allowed root
            // so outside probes always receive an access-denied error instead of NotFound.
            let _ = resolve_allowed_target_path_with_roots_for_data_dir(
                data_dir,
                trimmed,
                allowed_roots,
            )?;
            bail!("本地路径 '{}' 不存在", trimmed);
        }
    };
    if is_protected_system_path(&canon) {
        bail!(
            "{}禁止访问受保护的系统路径 '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if is_in_data_dir_path(data_dir, &canon) {
        bail!("{}禁止访问应用数据目录 '{}'", ACCESS_DENIED_PREFIX, trimmed);
    }
    if !allowed_roots
        .iter()
        .any(|root| path_eq_or_starts_with(&canon, root))
    {
        bail!(
            "{}路径 '{}' 不在允许的本地根目录范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(canon)
}

pub(super) fn resolve_allowed_existing_path_with_roots(
    coord: &SyncCoordinator,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    resolve_allowed_existing_path_with_roots_for_data_dir(
        coord.db.data_dir(),
        raw_path,
        allowed_roots,
    )
}

pub(super) fn resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
    data_dir: Option<&Path>,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    let canon =
        resolve_allowed_existing_path_with_roots_for_data_dir(data_dir, trimmed, allowed_roots)?;
    if allowed_roots
        .iter()
        .any(|root| path_eq_or_starts_with(root, &canon))
    {
        bail!(
            "{}禁止删除、重命名或移动已配置的本地根目录或其祖先目录 '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if overlaps_data_dir_path(data_dir, Path::new(trimmed))
        || overlaps_data_dir_path(data_dir, &canon)
    {
        bail!(
            "{}禁止删除、重命名或移动应用数据目录或其祖先目录 '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(canon)
}

pub(super) fn resolve_allowed_existing_strict_descendant_with_roots(
    coord: &SyncCoordinator,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
        coord.db.data_dir(),
        raw_path,
        allowed_roots,
    )
}

#[derive(Debug, Clone)]
pub(super) struct ResolvedLocalMutationPath {
    /// Non-dereferenced entry path (`canon_parent.join(fname)` for symlinks, `canon` otherwise).
    pub entry_path: PathBuf,
    /// Canonicalized target path for reading content or inspecting target type.
    pub target_path: PathBuf,
    /// Whether `entry_path` itself is a symlink.
    pub is_symlink: bool,
}

/// Resolves an existing local path for mutating operations (delete, rename, move, upload-move).
/// For confined symlinks, validates that the target stays inside `allowed_roots` and is not
/// dangling, then returns the non-dereferenced symlink entry path so mutations act on the link
/// itself without modifying or unlinking the underlying target.
pub(super) fn resolve_allowed_existing_mutation_path_with_roots(
    coord: &SyncCoordinator,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<ResolvedLocalMutationPath> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let stripped = strip_trailing_separators(Path::new(trimmed));
    if let Ok(meta) = std::fs::symlink_metadata(crate::path_utils::to_windows_io_path(&stripped)) {
        if meta.file_type().is_symlink() {
            let target_path =
                resolve_allowed_existing_path_with_roots(coord, trimmed, allowed_roots)?;
            let parent = stripped
                .parent()
                .ok_or_else(|| anyhow!("{}无法解析符号链接父目录", ACCESS_DENIED_PREFIX))?;
            let canon_parent = resolve_allowed_existing_path_with_roots(
                coord,
                &parent.to_string_lossy(),
                allowed_roots,
            )?;
            let fname = stripped
                .file_name()
                .ok_or_else(|| anyhow!("{}非法符号链接名称", ACCESS_DENIED_PREFIX))?;
            let entry_path = canon_parent.join(fname);
            if allowed_roots
                .iter()
                .any(|root| path_eq_or_starts_with(root, &entry_path))
            {
                bail!(
                    "{}禁止删除、重命名或移动已配置的本地根目录或其祖先目录 '{}'",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
            if overlaps_data_dir(coord, Path::new(trimmed)) || overlaps_data_dir(coord, &entry_path)
            {
                bail!(
                    "{}禁止删除、重命名或移动应用数据目录或其祖先目录 '{}'",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
            if is_protected_system_path(&entry_path) {
                bail!(
                    "{}禁止操作受保护的系统路径 '{}'",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
            return Ok(ResolvedLocalMutationPath {
                entry_path,
                target_path,
                is_symlink: true,
            });
        }
    }

    let canon =
        resolve_allowed_existing_strict_descendant_with_roots(coord, trimmed, allowed_roots)?;
    Ok(ResolvedLocalMutationPath {
        entry_path: canon.clone(),
        target_path: canon,
        is_symlink: false,
    })
}

pub async fn resolve_allowed_existing_path(
    coord: &SyncCoordinator,
    raw_path: &str,
) -> Result<PathBuf> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let raw_owned = raw_path.to_string();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "校验本地路径",
        move || resolve_allowed_existing_path_with_roots(&coord_c, &raw_owned, &allowed_roots),
    )
    .await
}

pub(super) fn resolve_allowed_target_path_with_roots_for_data_dir(
    data_dir: Option<&Path>,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let stripped = strip_trailing_separators(Path::new(trimmed));
    if std::fs::symlink_metadata(crate::path_utils::to_windows_io_path(&stripped)).is_ok() {
        let canon = canonicalize_clean(&stripped).map_err(|_| {
            anyhow!(
                "{}符号链接 '{}' 指向无效或越界目标",
                ACCESS_DENIED_PREFIX,
                trimmed
            )
        })?;
        if !is_path_within_allowed_roots_for_data_dir(data_dir, &canon, allowed_roots) {
            bail!(
                "{}路径 '{}' 不在允许的本地根目录范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        return Ok(canon);
    }

    let (canon_ancestor, resolved) = resolve_nonexistent_path_from_ancestor_inner(trimmed, false)?;
    if is_in_data_dir_path(data_dir, &canon_ancestor) {
        bail!("{}禁止访问应用数据目录 '{}'", ACCESS_DENIED_PREFIX, trimmed);
    }
    if !is_path_within_allowed_roots_for_data_dir(data_dir, &resolved, allowed_roots) {
        bail!(
            "{}目标路径 '{}' 不在允许的本地根目录范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if !crate::path_utils::to_windows_io_path(&canon_ancestor).is_dir() {
        bail!(
            "父路径 '{}' 不是目录",
            path_to_display_slash(&canon_ancestor)
        );
    }
    Ok(resolved)
}

pub(super) fn resolve_allowed_target_path_with_roots(
    coord: &SyncCoordinator,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    resolve_allowed_target_path_with_roots_for_data_dir(
        coord.db.data_dir(),
        raw_path,
        allowed_roots,
    )
}

pub async fn resolve_allowed_target_path(
    coord: &SyncCoordinator,
    raw_path: &str,
) -> Result<PathBuf> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let raw_owned = raw_path.to_string();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "校验本地目标路径",
        move || resolve_allowed_target_path_with_roots(&coord_c, &raw_owned, &allowed_roots),
    )
    .await
}

pub(super) fn check_symlink_confined_for_data_dir(
    data_dir: Option<&Path>,
    p: &Path,
    allowed_roots: &[PathBuf],
) -> Result<bool> {
    let meta = std::fs::symlink_metadata(crate::path_utils::to_windows_io_path(p))?;
    if meta.file_type().is_symlink() {
        let canon = canonicalize_clean(p).map_err(|_| {
            anyhow!(
                "{}拒绝跟随无效或越界符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            )
        })?;
        if !is_path_within_allowed_roots_for_data_dir(data_dir, &canon, allowed_roots) {
            bail!(
                "{}拒绝跟随指向允许根目录之外的符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            );
        }
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn check_symlink_confined(
    coord: &SyncCoordinator,
    p: &Path,
    allowed_roots: &[PathBuf],
) -> Result<bool> {
    check_symlink_confined_for_data_dir(coord.db.data_dir(), p, allowed_roots)
}

pub(super) fn ensure_tree_has_no_escaping_symlinks_cancellable(
    coord: &SyncCoordinator,
    root: &Path,
    allowed_roots: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<()> {
    for entry in WalkDir::new(root).follow_links(false) {
        check_blocking_fs_cancelled(cancel, "目录符号链接安全扫描")?;
        let entry = entry?;
        let _ = check_symlink_confined(coord, entry.path(), allowed_roots)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use crate::db::Database;
    use crate::models::*;
    use crate::path_utils::join_rel_path;

    #[test]
    fn test_protected_system_path_guard() {
        assert!(is_protected_system_path(Path::new("/")));
        assert!(is_protected_system_path(Path::new("/etc")));
        assert!(is_protected_system_path(Path::new("/etc/passwd")));
        assert!(is_protected_system_path(Path::new("/var/log/syslog")));
        assert!(is_protected_system_path(Path::new("/Media/../etc/passwd")));
        assert!(is_protected_system_path(Path::new("C:\\")));
        assert!(is_protected_system_path(Path::new(r"\\?\C:\")));
        assert!(is_protected_system_path(Path::new("//?/C:/")));
        assert!(is_protected_system_path(Path::new(r"\\?\D:")));
        assert!(!is_protected_system_path(Path::new("/Media/strm")));
        assert!(!is_protected_system_path(Path::new(r"\\?\C:\Media\strm")));

        // Cross-platform Windows system directories, UNC roots, and drive-relative paths
        for blocked in [
            r"C:\Windows",
            r"C:\Windows\System32",
            r"c:/windows/win.ini",
            r"\\?\C:\Windows\System32",
            r"\\.\C:\Windows\System32",
            "//./C:/Windows/System32",
            r"C:\Windows.\System32",
            r"C:\Windows \System32",
            r"C:\Program Files . \App",
            r"D:\Program Files",
            r"D:\Program Files\App",
            r"C:\Program Files (x86)\Legacy",
            r"C:\ProgramData\StrmFlow",
            r"E:\System Volume Information",
            r"F:\$Recycle.Bin\S-1-5-21",
            r"C:\Media\..\Windows\System32",
            r"\\server",
            r"\\server\share",
            r"\\server\share\",
            r"\\?\UNC\server\share",
            r"\\.\UNC\server\share",
            "//./UNC/server/share",
            "//nas/media",
            r"\\nas\media\strm\..",
            "C:foo",
            r"C:Media\strm",
            "d:relative",
        ] {
            assert!(
                is_protected_system_path(Path::new(blocked)),
                "is_protected_system_path must block '{}'",
                blocked
            );
            assert!(
                is_protected_system_path_lexical(Path::new(blocked)),
                "is_protected_system_path_lexical must block '{}'",
                blocked
            );
        }

        // Normal Windows media subdirectories remain allowed
        for allowed in [
            r"C:\Media\strm",
            r"D:\WindowsMedia\movies",
            r"\\?\C:\Media\strm\Anime",
            r"\\.\C:\Media\strm\Anime",
        ] {
            assert!(
                !is_protected_system_path(Path::new(allowed)),
                "is_protected_system_path must allow '{}'",
                allowed
            );
            assert!(
                !is_protected_system_path_lexical(Path::new(allowed)),
                "is_protected_system_path_lexical must allow '{}'",
                allowed
            );
        }

        // Test fake UNC allowed paths lexically so Windows CI does not trigger live SMB/DNS lookups
        for allowed_unc in [
            r"\\nas\media\strm\movies",
            r"\\?\UNC\nas\media\strm\movies",
            r"\\.\UNC\nas\media\strm\movies",
            "//nas/media/strm/movies",
        ] {
            assert!(
                !is_protected_system_path_lexical(Path::new(allowed_unc)),
                "is_protected_system_path_lexical must allow '{}'",
                allowed_unc
            );
            #[cfg(not(windows))]
            assert!(
                !is_protected_system_path(Path::new(allowed_unc)),
                "is_protected_system_path must allow '{}'",
                allowed_unc
            );
        }

        // Windows verbatim and Win32 device prefix stripping & breadcrumbs normalization
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\?\C:\Media\strm"),
            r"C:\Media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\.\C:\Media\strm"),
            r"C:\Media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\?\UNC\nas\media\strm"),
            r"\\nas\media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\.\UNC\nas\media\strm"),
            r"\\nas\media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str("//?/C:/Media/strm"),
            "C:/Media/strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str("//./C:/Media/strm"),
            "C:/Media/strm"
        );
        let crumbs = super::super::browse::build_local_breadcrumbs(Path::new(r"\\?\C:\Media\strm"));
        let crumb_paths: Vec<&str> = crumbs.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(crumb_paths, vec!["C:/", "C:/Media", "C:/Media/strm"]);

        let unc_crumbs = super::super::browse::build_local_breadcrumbs(Path::new(
            r"\\server\share\Movies\Anime",
        ));
        let unc_paths: Vec<&str> = unc_crumbs.iter().map(|c| c.path.as_str()).collect();
        let unc_names: Vec<&str> = unc_crumbs.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            unc_paths,
            vec![
                "//server/share",
                "//server/share/Movies",
                "//server/share/Movies/Anime"
            ]
        );
        assert_eq!(unc_names, vec!["//server/share", "Movies", "Anime"]);

        let verbatim_unc =
            super::super::browse::build_local_breadcrumbs(Path::new(r"\\?\UNC\server\share"));
        let verbatim_unc_paths: Vec<&str> = verbatim_unc.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(verbatim_unc_paths, vec!["//server/share"]);
    }

    #[test]
    fn test_is_in_data_dir_path_normalizes_dot_and_parent_segments() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();

        let unnorm_data_dir = tmp.path().join("foo").join("..").join("data").join(".");
        let unnorm_inside = tmp
            .path()
            .join("allowed")
            .join("..")
            .join("data")
            .join(".")
            .join("strmflow.db");
        let unnorm_exact = tmp.path().join("allowed").join("..").join("data");
        let outside = tmp.path().join("data_other").join("file.txt");

        assert!(is_in_data_dir_path(Some(&data_dir), &unnorm_inside));
        assert!(is_in_data_dir_path(Some(&data_dir), &unnorm_exact));
        assert!(is_in_data_dir_path(Some(&unnorm_data_dir), &unnorm_inside));
        assert!(!is_in_data_dir_path(Some(&data_dir), &outside));
    }

    #[tokio::test]
    async fn test_local_confinement_helpers_symlink_escapes_and_strm_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allowed_root = tmp.path().join("allowed");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(allowed_root.join("sub")).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let outside_secret = outside_dir.join("secret.txt");
        std::fs::write(&outside_secret, "TOP_SECRET").unwrap();
        let allowed_file = allowed_root.join("sub").join("movie.mkv");
        std::fs::write(&allowed_file, "fake-video").unwrap();
        let strm_outside = allowed_root.join("probe_outside.strm");
        std::fs::write(&strm_outside, outside_secret.to_string_lossy().as_bytes()).unwrap();
        let strm_inside = allowed_root.join("probe_inside.strm");
        std::fs::write(&strm_inside, allowed_file.to_string_lossy().as_bytes()).unwrap();

        let db_path = data_dir.join("strmflow.db");
        let db = Database::open(&db_path).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r1".into(),
            name: "Allowed".into(),
            path: allowed_root.to_string_lossy().to_string(),
        });
        // Attempting to smuggle data_dir or /etc into config must still be filtered out
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-bad-data".into(),
            name: "Data".into(),
            path: data_dir.to_string_lossy().to_string(),
        });
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-bad-sys".into(),
            name: "Etc".into(),
            path: "/etc".into(),
        });
        db.save_config(&cfg).await.unwrap();

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let roots = collect_allowed_local_roots(&coord).await.unwrap();
        let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
        let canon_data = canonicalize_clean(&data_dir).unwrap();
        assert!(roots.contains(&canon_allowed));
        assert!(!roots.contains(&canon_data));
        assert!(!roots.iter().any(|r| is_protected_system_path(r)));

        // Valid existing and non-existent target paths succeed
        assert!(
            resolve_allowed_existing_path(&coord, &allowed_file.to_string_lossy())
                .await
                .is_ok()
        );
        assert!(resolve_allowed_target_path(
            &coord,
            &allowed_root.join("new_dir/a.txt").to_string_lossy()
        )
        .await
        .is_ok());

        // Outside path, data_dir, and `..` traversal are rejected
        assert!(
            resolve_allowed_existing_path(&coord, &outside_secret.to_string_lossy())
                .await
                .is_err()
        );
        assert!(
            resolve_allowed_existing_path(&coord, &db_path.to_string_lossy())
                .await
                .is_err()
        );
        let traversal = format!("{}/../outside/secret.txt", allowed_root.display());
        assert!(resolve_allowed_existing_path(&coord, &traversal)
            .await
            .is_err());
        let non_exist_traversal = format!(
            "{}/nonexistent/../../outside/new.txt",
            allowed_root.display()
        );
        assert!(resolve_allowed_target_path(&coord, &non_exist_traversal)
            .await
            .is_err());

        // `.strm` preview must NOT probe files outside allowed roots
        let prev_out = preview_file(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: strm_outside.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(prev_out.strm_target_exists, None);

        // `.strm` preview DOES check existence for targets inside allowed roots
        let prev_in = preview_file(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: strm_inside.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(prev_in.strm_target_exists, Some(true));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let evil_file_link = allowed_root.join("evil_secret.txt");
            symlink(&outside_secret, &evil_file_link).unwrap();
            let evil_dir_link = allowed_root.join("sub").join("evil_dir");
            symlink(&outside_dir, &evil_dir_link).unwrap();
            let dangling_link = allowed_root.join("dangling.txt");
            symlink(outside_dir.join("will_be_created.txt"), &dangling_link).unwrap();

            // Direct symlink escapes and dangling symlinks rejected
            assert!(
                resolve_allowed_existing_path(&coord, &evil_file_link.to_string_lossy())
                    .await
                    .is_err()
            );
            assert!(
                resolve_allowed_target_path(&coord, &dangling_link.to_string_lossy())
                    .await
                    .is_err()
            );

            // search_files skips escaping symlinks
            let search = search_files(
                &coord,
                &FmSearchQuery {
                    medium: "local".into(),
                    drive_id: String::new(),
                    root_path: allowed_root.to_string_lossy().to_string(),
                    q: "secret".into(),
                    kind: "all".into(),
                    limit: 50,
                },
            )
            .await
            .unwrap();
            assert!(search.entries.is_empty());

            // copy_local_recursive rejects directory containing escaping symlink
            let copy_dst = allowed_root.join("copy_dst");
            std::fs::create_dir_all(&copy_dst).unwrap();
            let copy_res = transfer_items(
                &coord,
                &FmTransferReq {
                    src_medium: "local".into(),
                    src_drive_id: String::new(),
                    item_ids: vec![allowed_root.join("sub").to_string_lossy().to_string()],
                    dst_medium: "local".into(),
                    dst_drive_id: String::new(),
                    dst_folder_id: String::new(),
                    dst_path: copy_dst.to_string_lossy().to_string(),
                    delete_source: false,
                },
                false,
            )
            .await;
            assert!(copy_res.is_err());

            // delete_items rejects deleting escaping symlink or directory containing escaping symlink
            let del_link = delete_items(
                &coord,
                &FmDeleteReq {
                    medium: "local".into(),
                    drive_id: String::new(),
                    item_ids: vec![evil_file_link.to_string_lossy().to_string()],
                },
            )
            .await;
            assert!(del_link.is_err());
            assert!(outside_secret.exists());

            let del_dir = delete_items(
                &coord,
                &FmDeleteReq {
                    medium: "local".into(),
                    drive_id: String::new(),
                    item_ids: vec![allowed_root.join("sub").to_string_lossy().to_string()],
                },
            )
            .await;
            assert!(del_dir.is_err());
            assert!(outside_secret.exists());

            // organize_local_dir refuses to follow or delete escaping symlinks
            let org_res = organize_local_dir(
                &coord,
                &FmLocalOrganizeReq {
                    root_path: allowed_root.to_string_lossy().to_string(),
                    dry_run: false,
                    clean_empty_dirs: true,
                    clean_orphan_metas: true,
                    clean_zero_files: true,
                },
            )
            .await
            .unwrap();
            assert!(!org_res.errors.is_empty());
            assert!(outside_secret.exists());
        }
    }

    #[tokio::test]
    async fn test_operator_allowlist_and_nonexistent_configured_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allow_base = tmp.path().join("allowed_base");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allow_base).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        // Configured task STRM output directory does not yet exist on disk
        let new_task_strm = allow_base.join("strm_not_created_yet").join("Anime");
        let new_default_strm = allow_base.join("default_not_created_yet");

        let db = Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-outside".into(),
            name: "SmuggledOutside".into(),
            path: outside_dir.to_string_lossy().to_string(),
        });
        cfg.strm_defaults.default_strm_output_root = new_default_strm.to_string_lossy().to_string();
        db.save_config(&cfg).await.unwrap();

        let task = SyncTask {
            id: "task-initial".into(),
            name: "InitialSync".into(),
            enabled: true,
            drive_id: "drv-1".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv-1".into(),
            local_mount_root: outside_dir.to_string_lossy().to_string(),
            strm_output_dir: new_task_strm.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher)
            .with_allowed_local_roots(vec![allow_base.clone()]);

        let roots = collect_allowed_local_roots(&coord).await.unwrap();
        let canon_outside = canonicalize_clean(&outside_dir).unwrap();
        let canon_base = canonicalize_clean(&allow_base).unwrap();
        let expected_task_strm = canon_base.join("strm_not_created_yet").join("Anime");
        let expected_default_strm = canon_base.join("default_not_created_yet");

        // Smuggled outside roots (from file_manager_roots and task.local_mount_root) MUST be excluded
        assert!(!roots.contains(&canon_outside));
        // Non-existent configured strm_output_dir and default_strm_output_root under allow_base MUST be preserved
        assert!(roots.contains(&expected_task_strm));
        assert!(roots.contains(&expected_default_strm));

        // Target resolution for initial sync / compare-strm inside non-existent configured root MUST succeed
        assert!(
            resolve_allowed_target_path(&coord, &new_task_strm.to_string_lossy())
                .await
                .is_ok()
        );
        assert!(resolve_allowed_target_path(
            &coord,
            &new_task_strm.join("Show/S01E01.strm").to_string_lossy()
        )
        .await
        .is_ok());
        // Sibling outside the configured non-existent root is still rejected
        assert!(resolve_allowed_target_path(
            &coord,
            &allow_base
                .join("unconfigured_other/a.strm")
                .to_string_lossy()
        )
        .await
        .is_err());
        // Outside dir is rejected
        assert!(
            resolve_allowed_existing_path(&coord, &outside_dir.to_string_lossy())
                .await
                .is_err()
        );
    }

    #[test]
    fn test_join_rel_path_rejects_traversal_and_enforces_containment() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("out");
        std::fs::create_dir_all(&base).unwrap();

        for bad in [
            r"..\canary.mkv",
            "../canary.mkv",
            "..",
            ".",
            "a/../../b.mkv",
            "/etc/passwd",
            "bad\0.nfo",
        ] {
            assert!(
                join_rel_path(&base, bad).is_err(),
                "join_rel_path must reject '{}'",
                bad
            );
        }

        let ok = join_rel_path(&base, "ShowA/Season 1/E01.nfo").unwrap();
        assert_eq!(ok, base.join("ShowA").join("Season 1").join("E01.nfo"));
    }

    #[test]
    fn test_validate_single_name_rejects_separators_traversal_and_empty() {
        assert_eq!(validate_single_name("Movie.mkv").unwrap(), "Movie.mkv");
        assert_eq!(validate_single_name("  Season 1  ").unwrap(), "Season 1");
        for bad in ["", "   ", ".", "..", "a/b", "a\\b", "../etc", "bad\0name"] {
            assert!(
                validate_single_name(bad).is_err(),
                "validate_single_name must reject '{}'",
                bad
            );
        }
    }

    #[test]
    fn test_strip_trailing_separators_preserves_roots_and_detects_trailing_slash_symlinks() {
        assert_eq!(
            strip_trailing_separators(Path::new("/")),
            PathBuf::from("/")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("///")),
            PathBuf::from("/")
        );
        assert_eq!(
            strip_trailing_separators(Path::new(r"C:\")),
            PathBuf::from(r"C:\")
        );
        assert_eq!(
            strip_trailing_separators(Path::new(r"C:\\\")),
            PathBuf::from(r"C:\")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("C:/")),
            PathBuf::from("C:/")
        );
        assert_eq!(
            strip_trailing_separators(Path::new(r"\\?\C:\")),
            PathBuf::from(r"\\?\C:\")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("/allowed/link_in/")),
            PathBuf::from("/allowed/link_in")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("/allowed/link_in///")),
            PathBuf::from("/allowed/link_in")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("/allowed/link_in/.")),
            PathBuf::from("/allowed/link_in")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("./logs/")),
            PathBuf::from("./logs")
        );
        assert_eq!(
            strip_trailing_separators(Path::new(".")),
            PathBuf::from(".")
        );
        assert_eq!(strip_trailing_separators(Path::new("")), PathBuf::from(""));

        #[cfg(unix)]
        {
            let tmp = tempfile::tempdir().unwrap();
            let real_dir = tmp.path().join("real_dir");
            let link_dir = tmp.path().join("link_in");
            std::fs::create_dir_all(&real_dir).unwrap();
            std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();

            let with_slash = PathBuf::from(format!("{}/", link_dir.display()));
            let with_dot = PathBuf::from(format!("{}/.", link_dir.display()));
            assert!(is_direct_symlink(&link_dir));
            assert!(
                is_direct_symlink(&with_slash),
                "trailing slash must not bypass symlink detection on POSIX"
            );
            assert!(
                is_direct_symlink(&with_dot),
                "trailing /. must not bypass symlink detection on POSIX"
            );
            assert!(!is_direct_symlink(&real_dir));
        }
    }

    #[test]
    fn test_validate_mount_sign_file_policy_and_trailing_slash_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allowed_dir = tmp.path().join("allowed");
        let rclone_dir = tmp.path().join("rclone");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allowed_dir).unwrap();
        std::fs::create_dir_all(&rclone_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let data_db = data_dir.join("strmflow.db");
        let outside_secret = outside_dir.join("secret.txt");
        let outside_missing = outside_dir.join("missing.txt");
        let allowed_ok = allowed_dir.join(".mount_ok");
        let rclone_ok = rclone_dir.join(".mount_ok");
        let rclone_missing = rclone_dir.join(".mount_missing");
        std::fs::write(&data_db, b"db").unwrap();
        std::fs::write(&outside_secret, b"secret").unwrap();
        std::fs::write(&allowed_ok, b"ok").unwrap();
        std::fs::write(&rclone_ok, b"ok").unwrap();

        // 1. Operator-restricted policy (STRMFLOW_ALLOWED_LOCAL_ROOTS = allowed_dir, rclone_dir)
        let restricted = MountSignFilePolicy {
            data_dir: Some(data_dir.clone()),
            raw_data_dir: None,
            allowed_local_roots: vec![allowed_dir.clone(), rclone_dir.clone()],
        };
        assert!(
            validate_mount_sign_file_with_policy(&restricted, &rclone_ok.to_string_lossy()).is_ok()
        );
        assert!(validate_mount_sign_file_with_policy(
            &restricted,
            &rclone_missing.to_string_lossy()
        )
        .is_ok());
        for bad in [
            outside_secret.to_string_lossy().to_string(),
            outside_missing.to_string_lossy().to_string(),
            data_db.to_string_lossy().to_string(),
            format!("{}/../outside/secret.txt", allowed_dir.to_string_lossy()),
        ] {
            let err = validate_mount_sign_file_with_policy(&restricted, &bad).unwrap_err();
            assert!(
                is_access_denied_error(&err.to_string()),
                "expected access denied for '{}', got: {}",
                bad,
                err
            );
        }

        // 2. Unrestricted self-hosted policy (STRMFLOW_ALLOWED_LOCAL_ROOTS unset)
        let unrestricted = MountSignFilePolicy {
            data_dir: Some(data_dir.clone()),
            raw_data_dir: None,
            allowed_local_roots: Vec::new(),
        };
        assert!(validate_mount_sign_file_with_policy(
            &unrestricted,
            &outside_secret.to_string_lossy()
        )
        .is_ok());
        assert!(validate_mount_sign_file_with_policy(
            &unrestricted,
            &outside_missing.to_string_lossy()
        )
        .is_ok());
        // Missing sign_file directly under filesystem root or a non-existent top-level dir
        // (e.g. unmounted Docker `/Media/.mount_ok` or Windows `X:\.mount_ok` whose nearest
        // existing ancestor is `/` or `X:\`) must be allowed in unrestricted mode so downstream
        // mount probes report dropped-mount (HTTP 400) instead of HTTP 403, while restricted mode,
        // the root itself, and protected subtrees remain denied.
        let fs_root = tmp.path().ancestors().last().unwrap();
        let unmounted_top_level = fs_root
            .join("strmflow_nonexistent_mount_dir_test")
            .join(".mount_ok");
        let root_direct_missing = fs_root.join(".strmflow_nonexistent_mount_ok");
        for allowed_missing in [&unmounted_top_level, &root_direct_missing] {
            let s = allowed_missing.to_string_lossy();
            assert!(
                validate_mount_sign_file_with_policy(&unrestricted, &s).is_ok(),
                "unrestricted mode should allow missing sign_file under root: {}",
                s
            );
            let err = validate_mount_sign_file_with_policy(&restricted, &s).unwrap_err();
            assert!(
                is_access_denied_error(&err.to_string()),
                "restricted mode must deny '{}', got: {}",
                s,
                err
            );
        }
        let err_root =
            validate_mount_sign_file_with_policy(&unrestricted, &fs_root.to_string_lossy())
                .unwrap_err();
        assert!(
            is_access_denied_error(&err_root.to_string()),
            "root path '{}' itself must remain denied, got: {}",
            fs_root.display(),
            err_root
        );

        // Still blocks --data-dir and `..` traversal
        for bad in [
            data_db.to_string_lossy().to_string(),
            data_dir.join("missing.db").to_string_lossy().to_string(),
            format!("{}/../outside/secret.txt", allowed_dir.to_string_lossy()),
        ] {
            let err = validate_mount_sign_file_with_policy(&unrestricted, &bad).unwrap_err();
            assert!(
                is_access_denied_error(&err.to_string()),
                "expected access denied in unrestricted mode for '{}', got: {}",
                bad,
                err
            );
        }

        // 3. Unix trailing-slash symlink confinement bypass regressions
        #[cfg(unix)]
        {
            let escape_link = allowed_dir.join("escape_link");
            let escape_data = allowed_dir.join("escape_data");
            let dangling = allowed_dir.join("dangling");
            std::os::unix::fs::symlink(&outside_secret, &escape_link).unwrap();
            std::os::unix::fs::symlink(&data_db, &escape_data).unwrap();
            std::os::unix::fs::symlink(&outside_missing, &dangling).unwrap();

            let canon_allowed = canonicalize_clean(&allowed_dir).unwrap();
            let allowed_roots = vec![canon_allowed];

            let trailing_cases = [
                format!("{}/", escape_link.to_string_lossy()),
                format!("{}///", escape_link.to_string_lossy()),
                format!("{}/.", escape_link.to_string_lossy()),
                format!("{}/sub", escape_link.to_string_lossy()),
                format!("{}/", escape_data.to_string_lossy()),
                format!("{}/", dangling.to_string_lossy()),
            ];

            for case in &trailing_cases {
                let err_target = resolve_allowed_target_path_with_roots_for_data_dir(
                    Some(&data_dir),
                    case,
                    &allowed_roots,
                )
                .unwrap_err();
                assert!(
                    is_access_denied_error(&err_target.to_string()),
                    "resolve_allowed_target_path must deny '{}', got: {}",
                    case,
                    err_target
                );

                let err_sign = validate_mount_sign_file_with_policy(&restricted, case).unwrap_err();
                assert!(
                    is_access_denied_error(&err_sign.to_string()),
                    "validate_mount_sign_file (restricted) must deny '{}', got: {}",
                    case,
                    err_sign
                );
            }

            // Unrestricted mode must still deny trailing-slash symlinks to --data-dir, /etc/passwd, /etc/<missing>, and dangling symlinks
            for case in [
                "/etc/passwd".to_string(),
                "/etc/strmflow_nonexistent_mount_ok".to_string(),
                format!("{}/", escape_data.to_string_lossy()),
                format!("{}/", dangling.to_string_lossy()),
            ] {
                let err = validate_mount_sign_file_with_policy(&unrestricted, &case).unwrap_err();
                assert!(
                    is_access_denied_error(&err.to_string()),
                    "validate_mount_sign_file (unrestricted) must deny '{}', got: {}",
                    case,
                    err
                );
            }
        }
    }

    #[test]
    fn test_scoped_root_validator_enforces_allowed_roots_and_data_dir_exclusion() {
        let tmp = tempfile::tempdir().unwrap();
        let allowed_root = tmp.path().join("allowed_media");
        let outside_root = tmp.path().join("outside_media");
        let nested_data_dir = allowed_root.join("app_data");
        std::fs::create_dir_all(&nested_data_dir).unwrap();
        std::fs::create_dir_all(&outside_root).unwrap();

        let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
        let canon_data = canonicalize_clean(&nested_data_dir).unwrap();

        // Root outside allowed_roots must be denied at creation.
        let err_outside = crate::strm::ScopedRootValidator::with_guards(
            &outside_root,
            Some(vec![canon_allowed.clone()]),
            Some(canon_data.clone()),
        )
        .unwrap_err();
        assert!(is_access_denied_error(&err_outside.to_string()));

        // Root inside data_dir must be denied at creation even when data_dir is nested under allowed_root.
        let err_data_root = crate::strm::ScopedRootValidator::with_guards(
            &nested_data_dir,
            Some(vec![canon_allowed.clone()]),
            Some(canon_data.clone()),
        )
        .unwrap_err();
        assert!(is_access_denied_error(&err_data_root.to_string()));

        // Valid allowed root accepts normal media paths and rejects paths descending into nested data_dir.
        let mut validator = crate::strm::ScopedRootValidator::with_guards(
            &allowed_root,
            Some(vec![canon_allowed.clone()]),
            Some(canon_data.clone()),
        )
        .unwrap();
        let ok = validator.target_strm_path("Anime/S01E01.mkv").unwrap();
        assert_eq!(ok, allowed_root.join("Anime").join("S01E01.strm"));

        let err_nested_data = validator.safe_join("app_data/strmflow.db").unwrap_err();
        assert!(is_access_denied_error(&err_nested_data.to_string()));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_to_data = allowed_root.join("sneaky_data_link");
            symlink(&nested_data_dir, &link_to_data).unwrap();
            let err_symlink_data = validator
                .safe_join("sneaky_data_link/strmflow.db")
                .unwrap_err();
            assert!(is_access_denied_error(&err_symlink_data.to_string()));
        }
    }

    #[test]
    fn test_data_dir_ancestor_helpers_lexical_canonical_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let app_dir = tmp.path().join("app");
        let data_dir = app_dir.join("data");
        let disjoint_dir = tmp.path().join("media");
        let sibling_prefix = app_dir.join("data_backup");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&disjoint_dir).unwrap();
        std::fs::create_dir_all(&sibling_prefix).unwrap();

        // Direct parent, grandparent, trailing separators, and dot/parent segments
        let app_with_slash = PathBuf::from(format!("{}/", app_dir.display()));
        let app_with_dot = PathBuf::from(format!("{}/.", app_dir.display()));
        let unnorm_app = app_dir.join("data_backup").join("..");
        for anc in [
            tmp.path(),
            app_dir.as_path(),
            app_with_slash.as_path(),
            app_with_dot.as_path(),
            unnorm_app.as_path(),
        ] {
            assert!(
                is_ancestor_of_data_dir_path(Some(&data_dir), anc),
                "expected strict ancestor for '{}'",
                anc.display()
            );
            assert!(
                overlaps_data_dir_path(Some(&data_dir), anc),
                "expected overlap for '{}'",
                anc.display()
            );
        }

        // data_dir itself and its children overlap, but are not strict ancestors
        let inside = data_dir.join("strmflow.db");
        assert!(!is_ancestor_of_data_dir_path(Some(&data_dir), &data_dir));
        assert!(!is_ancestor_of_data_dir_path(Some(&data_dir), &inside));
        assert!(overlaps_data_dir_path(Some(&data_dir), &data_dir));
        assert!(overlaps_data_dir_path(Some(&data_dir), &inside));

        // Disjoint directories and sibling prefixes remain unaffected
        for ok in [disjoint_dir.as_path(), sibling_prefix.as_path()] {
            assert!(!is_ancestor_of_data_dir_path(Some(&data_dir), ok));
            assert!(!overlaps_data_dir_path(Some(&data_dir), ok));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_to_app = tmp.path().join("app_link");
            symlink(&app_dir, &link_to_app).unwrap();
            let link_with_slash = PathBuf::from(format!("{}/", link_to_app.display()));
            let link_to_data = tmp.path().join("data_link");
            symlink(&data_dir, &link_to_data).unwrap();

            assert!(is_ancestor_of_data_dir_path(Some(&data_dir), &link_to_app));
            assert!(is_ancestor_of_data_dir_path(
                Some(&data_dir),
                &link_with_slash
            ));
            assert!(overlaps_data_dir_path(Some(&data_dir), &link_to_app));
            assert!(overlaps_data_dir_path(Some(&data_dir), &link_with_slash));
            assert!(overlaps_data_dir_path(Some(&data_dir), &link_to_data));

            // Also verify when data_dir itself is referenced through a symlinked ancestor
            let symlinked_data_dir = link_to_app.join("data");
            assert!(is_ancestor_of_data_dir_path(
                Some(&symlinked_data_dir),
                &app_dir
            ));
            assert!(is_ancestor_of_data_dir_path(
                Some(&symlinked_data_dir),
                &link_to_app
            ));
        }
    }

    #[tokio::test]
    async fn test_data_dir_ancestors_blocked_in_root_validation_operator_bases_and_mutations() {
        let tmp = tempfile::tempdir().unwrap();
        let app_dir = tmp.path().join("app");
        let data_dir = app_dir.join("data");
        let disjoint_dir = tmp.path().join("media");
        let disjoint_sub = disjoint_dir.join("movies");
        let non_existent_sibling = tmp.path().join("new_media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&disjoint_sub).unwrap();

        let db = Database::open(&data_dir.join("strmflow.db")).unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        // Root validation rejects grandparent, parent, trailing separators, and data_dir itself
        let parent_slash = format!("{}/", app_dir.display());
        let parent_dot = format!("{}/.", app_dir.display());
        for bad in [
            tmp.path().to_string_lossy().to_string(),
            app_dir.to_string_lossy().to_string(),
            parent_slash.clone(),
            parent_dot.clone(),
            data_dir.to_string_lossy().to_string(),
        ] {
            let err_existing = validate_configured_local_root(&coord, &bad, true).unwrap_err();
            assert!(
                is_access_denied_error(&err_existing.to_string()),
                "expected ACCESS_DENIED for existing root '{}', got: {}",
                bad,
                err_existing
            );
            let err_any = validate_configured_local_root(&coord, &bad, false).unwrap_err();
            assert!(
                is_access_denied_error(&err_any.to_string()),
                "expected ACCESS_DENIED for root '{}', got: {}",
                bad,
                err_any
            );
        }

        // Disjoint existing and non-existent sibling roots continue to work
        assert!(
            validate_configured_local_root(&coord, &disjoint_dir.to_string_lossy(), true).is_ok()
        );
        assert!(validate_configured_local_root(
            &coord,
            &non_existent_sibling.to_string_lossy(),
            false
        )
        .is_ok());

        // Operator allowlist skips ancestors of data_dir while keeping disjoint bases
        let bases = resolve_operator_allowed_local_bases_for_policy(
            Some(&data_dir),
            &[
                tmp.path().to_path_buf(),
                app_dir.clone(),
                data_dir.clone(),
                disjoint_dir.clone(),
            ],
        );
        let canon_disjoint = canonicalize_clean(&disjoint_dir).unwrap();
        assert_eq!(bases, vec![canon_disjoint.clone()]);

        // Defense in depth: even if legacy config includes an enclosing ancestor root,
        // strict-descendant mutation checks reject ancestors of data_dir with ACCESS_DENIED
        let canon_run = canonicalize_clean(tmp.path()).unwrap();
        let legacy_roots = vec![canon_run];
        for bad in [
            app_dir.to_string_lossy().to_string(),
            parent_slash.clone(),
            parent_dot.clone(),
        ] {
            let err = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
                Some(&data_dir),
                &bad,
                &legacy_roots,
            )
            .unwrap_err();
            assert!(
                is_access_denied_error(&err.to_string()),
                "expected ACCESS_DENIED for strict descendant '{}', got: {}",
                bad,
                err
            );
        }

        // Disjoint child under the same enclosing root remains mutable
        let ok_child = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
            Some(&data_dir),
            &disjoint_sub.to_string_lossy(),
            &legacy_roots,
        )
        .unwrap();
        assert_eq!(ok_child, canonicalize_clean(&disjoint_sub).unwrap());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let app_link = tmp.path().join("app_symlink");
            symlink(&app_dir, &app_link).unwrap();
            let app_link_slash = format!("{}/", app_link.display());

            for bad in [app_link.to_string_lossy().to_string(), app_link_slash] {
                let err_root = validate_configured_local_root(&coord, &bad, true).unwrap_err();
                assert!(
                    is_access_denied_error(&err_root.to_string()),
                    "expected ACCESS_DENIED for symlinked ancestor root '{}', got: {}",
                    bad,
                    err_root
                );
                let err_mut = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
                    Some(&data_dir),
                    &bad,
                    &legacy_roots,
                )
                .unwrap_err();
                assert!(
                    is_access_denied_error(&err_mut.to_string()),
                    "expected ACCESS_DENIED for symlinked ancestor mutation '{}', got: {}",
                    bad,
                    err_mut
                );
            }

            let bases_with_symlink = resolve_operator_allowed_local_bases_for_policy(
                Some(&data_dir),
                &[app_link, disjoint_dir],
            );
            assert_eq!(bases_with_symlink, vec![canon_disjoint]);
        }
    }

    #[test]
    fn test_local_confinement_context_rules_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let allowed_root = tmp.path().join("allowed");
        let nested_data_dir = allowed_root.join("internal_data");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&nested_data_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let allowed_file = allowed_root.join("movie.mkv");
        let data_file = nested_data_dir.join("strmflow.db");
        let outside_file = outside_dir.join("secret.txt");
        std::fs::write(&allowed_file, "ok").unwrap();
        std::fs::write(&data_file, "db").unwrap();
        std::fs::write(&outside_file, "secret").unwrap();

        let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
        let canon_allowed_file = canonicalize_clean(&allowed_file).unwrap();
        let canon_data_dir = canonicalize_clean(&nested_data_dir).unwrap();
        let canon_data_file = canonicalize_clean(&data_file).unwrap();
        let canon_outside_file = canonicalize_clean(&outside_file).unwrap();

        let ctx = LocalConfinementContext::new(Some(&nested_data_dir), vec![canon_allowed.clone()]);

        assert!(ctx.is_canonical_path_allowed(&canon_allowed));
        assert!(ctx.is_canonical_path_allowed(&canon_allowed_file));
        assert!(!ctx.is_canonical_path_allowed(&canon_data_dir));
        assert!(!ctx.is_canonical_path_allowed(&canon_data_file));
        assert!(!ctx.is_canonical_path_allowed(&canon_outside_file));

        for protected in [
            Path::new("/"),
            Path::new("/etc/passwd"),
            Path::new("/var/log/syslog"),
            Path::new(r"C:\Windows\System32"),
            Path::new(r"\\?\C:\"),
            Path::new(r"\\server\share"),
        ] {
            assert!(
                !ctx.is_canonical_path_allowed(protected),
                "expected protected path {:?} to be rejected",
                protected
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let good_link = allowed_root.join("good_link.mkv");
            let escape_link = allowed_root.join("escape_link.txt");
            let data_link = allowed_root.join("data_link.db");
            let dangling_link = allowed_root.join("dangling_link.txt");

            symlink(&allowed_file, &good_link).unwrap();
            symlink(&outside_file, &escape_link).unwrap();
            symlink(&data_file, &data_link).unwrap();
            symlink(outside_dir.join("missing.txt"), &dangling_link).unwrap();

            assert_eq!(
                ctx.check_symlink_target(&good_link).unwrap(),
                canon_allowed_file
            );
            assert!(ctx.check_symlink_target(&escape_link).is_err());
            assert!(ctx.check_symlink_target(&data_link).is_err());
            assert!(ctx.check_symlink_target(&dangling_link).is_err());
        }
    }

    #[test]
    fn test_confinement_helpers_handle_verbatim_prefixes_and_platform_casing() {
        let tmp = tempfile::tempdir().unwrap();
        let allowed_root = tmp.path().join("MediaRoot");
        let nested_data_dir = allowed_root.join("AppData");
        let allowed_show = allowed_root.join("NewShow");
        std::fs::create_dir_all(&nested_data_dir).unwrap();
        std::fs::create_dir_all(&allowed_show).unwrap();

        let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
        let canon_data = canonicalize_clean(&nested_data_dir).unwrap();
        let canon_show = canonicalize_clean(&allowed_show).unwrap();
        let data_db = canon_data.join("strmflow.db");

        // Verbatim-prefixed paths must still be blocked when inside data_dir and allowed when under allowed_root.
        let verbatim_data_db = PathBuf::from(format!(r"\\?\{}", data_db.to_string_lossy()));
        let verbatim_show = PathBuf::from(format!(r"\\?\{}", canon_show.to_string_lossy()));

        assert!(is_in_data_dir_lexical(Some(&canon_data), &verbatim_data_db));
        assert!(is_in_data_dir_path(Some(&canon_data), &verbatim_data_db));
        assert!(overlaps_data_dir_path(Some(&canon_data), &verbatim_data_db));
        assert!(is_ancestor_of_data_dir_path(
            Some(&canon_data),
            &PathBuf::from(format!(r"\\?\{}", canon_allowed.to_string_lossy()))
        ));

        let ctx = LocalConfinementContext::new(Some(&canon_data), vec![canon_allowed.clone()]);
        assert!(!ctx.is_canonical_path_allowed(&verbatim_data_db));
        assert!(ctx.is_canonical_path_allowed(&verbatim_show));
        assert!(!is_path_within_allowed_roots_for_data_dir(
            Some(&canon_data),
            &verbatim_data_db,
            std::slice::from_ref(&canon_allowed),
        ));
        assert!(is_path_within_allowed_roots_for_data_dir(
            Some(&canon_data),
            &verbatim_show,
            std::slice::from_ref(&canon_allowed),
        ));

        // On Linux, path comparisons remain strictly case-sensitive.
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let upper_data = Path::new("/App/Data");
            let lower_db = Path::new("/app/data/strmflow.db");
            assert!(!is_in_data_dir_lexical(Some(upper_data), lower_db));
            assert!(!is_in_data_dir_path(Some(upper_data), lower_db));
            assert!(!is_ancestor_of_data_dir_path(
                Some(upper_data),
                Path::new("/app")
            ));
            assert!(!overlaps_data_dir_path(Some(upper_data), lower_db));
        }

        // On Windows, case-variant paths must enforce data-dir isolation and allow mixed-case roots.
        #[cfg(windows)]
        {
            let data_dir = Path::new(r"C:\App\data");
            let case_variant_db = Path::new(r"c:\app\data\strmflow.db");
            let case_variant_ancestor = Path::new(r"c:\app");
            let allowed_media_root = PathBuf::from(r"C:\Media\strm");
            let mixed_case_child = Path::new(r"c:\media\strm\NewShow");

            assert!(is_in_data_dir_lexical(Some(data_dir), case_variant_db));
            assert!(is_in_data_dir_path(Some(data_dir), case_variant_db));
            assert!(is_ancestor_of_data_dir_path(
                Some(data_dir),
                case_variant_ancestor
            ));
            assert!(overlaps_data_dir_path(Some(data_dir), case_variant_db));
            assert!(overlaps_data_dir_path(
                Some(data_dir),
                case_variant_ancestor
            ));

            let win_ctx = LocalConfinementContext::new(
                Some(data_dir),
                vec![PathBuf::from(r"C:\App"), allowed_media_root.clone()],
            );
            assert!(!win_ctx.is_canonical_path_allowed(case_variant_db));
            assert!(!win_ctx.is_canonical_path_allowed(Path::new(r"c:\app\data")));
            assert!(win_ctx.is_canonical_path_allowed(mixed_case_child));

            assert!(!is_path_within_allowed_roots_for_data_dir(
                Some(data_dir),
                case_variant_db,
                &[PathBuf::from(r"C:\App")],
            ));
            assert!(is_path_within_allowed_roots_for_data_dir(
                Some(data_dir),
                mixed_case_child,
                std::slice::from_ref(&allowed_media_root),
            ));
        }

        // On macOS, case-variant APFS paths must enforce data-dir isolation and allow mixed-case roots.
        #[cfg(target_os = "macos")]
        {
            let data_dir = Path::new("/Users/Test/AppData");
            let case_variant_db = Path::new("/users/test/appdata/strmflow.db");
            let case_variant_ancestor = Path::new("/users/test");
            let allowed_media_root = PathBuf::from("/Users/Test/Media");
            let mixed_case_root = Path::new("/users/test/media");
            let mixed_case_child = Path::new("/users/test/media/NewShow");

            assert!(is_in_data_dir_lexical(Some(data_dir), case_variant_db));
            assert!(is_in_data_dir_path(Some(data_dir), case_variant_db));
            assert!(is_ancestor_of_data_dir_path(
                Some(data_dir),
                case_variant_ancestor
            ));
            assert!(overlaps_data_dir_path(Some(data_dir), case_variant_db));
            assert!(overlaps_data_dir_path(
                Some(data_dir),
                case_variant_ancestor
            ));

            let mac_ctx = LocalConfinementContext::new(
                Some(data_dir),
                vec![PathBuf::from("/Users/Test"), allowed_media_root.clone()],
            );
            assert!(!mac_ctx.is_canonical_path_allowed(case_variant_db));
            assert!(!mac_ctx.is_canonical_path_allowed(Path::new("/users/test/appdata")));
            assert!(mac_ctx.is_canonical_path_allowed(mixed_case_root));
            assert!(mac_ctx.is_canonical_path_allowed(mixed_case_child));

            assert!(!is_path_within_allowed_roots_for_data_dir(
                Some(data_dir),
                case_variant_db,
                &[PathBuf::from("/Users/Test")],
            ));
            assert!(is_path_within_allowed_roots_for_data_dir(
                Some(data_dir),
                mixed_case_child,
                std::slice::from_ref(&allowed_media_root),
            ));
        }
    }

    #[test]
    fn test_macos_temp_dir_carve_out_and_protected_roots() {
        // Cross-platform verification of macOS temp directory carve-out helper.
        assert!(is_allowed_macos_temp_path(Path::new(
            "/var/folders/ab/cd1234/T/strmflow"
        )));
        assert!(is_allowed_macos_temp_path(Path::new(
            "/private/var/folders/ab/cd1234/T/strmflow"
        )));
        assert!(is_allowed_macos_temp_path(Path::new(
            "/Private/Var/Folders/ab/cd1234/T/strmflow"
        )));
        assert!(!is_allowed_macos_temp_path(Path::new("/var/folders2/tmp")));
        assert!(!is_allowed_macos_temp_path(Path::new("/var/root")));
        assert!(!is_allowed_macos_temp_path(Path::new("/var/db")));
        assert!(!is_allowed_macos_temp_path(Path::new("/var/run")));
        assert!(!is_allowed_macos_temp_path(Path::new("/private/var/db")));

        // On macOS, tempfile::tempdir() under /var/folders is allowed while /System, /Library,
        // and non-temp /var subtrees remain protected (case-insensitively).
        #[cfg(target_os = "macos")]
        {
            let tmp = tempfile::tempdir().expect("create macOS tempdir");
            assert!(
                !is_protected_system_path(tmp.path()),
                "macOS tempdir '{}' must not be treated as a protected system path",
                tmp.path().display()
            );
            assert!(!is_protected_system_path_lexical(tmp.path()));
            assert!(!is_protected_system_path(Path::new(
                "/var/folders/xx/yyyy/T/test"
            )));
            assert!(!is_protected_system_path(Path::new(
                "/private/var/folders/xx/yyyy/T/test"
            )));

            for blocked in [
                "/System",
                "/system",
                "/System/Library/CoreServices",
                "/Library",
                "/library",
                "/Library/Preferences",
                "/var/root",
                "/var/db",
                "/var/run",
                "/var/folders/../db",
                "/private/var/db",
            ] {
                assert!(
                    is_protected_system_path(Path::new(blocked)),
                    "macOS is_protected_system_path must block '{}'",
                    blocked
                );
            }
            for blocked_lex in [
                "/System",
                "/system",
                "/Library",
                "/library",
                "/var/root",
                "/var/db",
                "/var/run",
                "/var/folders/../db",
            ] {
                assert!(
                    is_protected_system_path_lexical(Path::new(blocked_lex)),
                    "macOS is_protected_system_path_lexical must block '{}'",
                    blocked_lex
                );
            }
        }
    }
}
