use crate::job_control::JobControl;
use anyhow::Result;
use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

/// Returns `true` if `raw` begins with a Windows verbatim or Win32 device UNC prefix
/// (`\\?\UNC\`, `//?/UNC/`, `\\.\UNC\`, or `//./UNC/`, case-insensitively).
pub fn has_windows_unc_device_prefix(raw: &str) -> bool {
    raw.get(..8).is_some_and(|p| {
        p.eq_ignore_ascii_case(r"\\?\UNC\")
            || p.eq_ignore_ascii_case(r"\\.\UNC\")
            || p.eq_ignore_ascii_case("//?/UNC/")
            || p.eq_ignore_ascii_case("//./UNC/")
    })
}

/// Strips Windows extended-length verbatim and Win32 device prefixes
/// (`\\?\`, `\\?\UNC\`, `//?/`, `//?/UNC/`, `\\.\`, `\\.\UNC\`, `//./`, `//./UNC/`)
/// so canonicalized paths work consistently in containment checks, breadcrumbs, and JSON output.
pub fn strip_windows_verbatim_prefix_str(raw: &str) -> String {
    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\UNC\") || p.eq_ignore_ascii_case(r"\\.\UNC\"))
    {
        return format!(r"\\{}", &raw[8..]);
    }
    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("//?/UNC/") || p.eq_ignore_ascii_case("//./UNC/"))
    {
        return format!("//{}", &raw[8..]);
    }
    if let Some(rest) = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
        .or_else(|| raw.strip_prefix(r"\\.\"))
        .or_else(|| raw.strip_prefix("//./"))
    {
        return rest.to_string();
    }
    raw.to_string()
}

/// Strips Windows extended-length verbatim and Win32 device prefixes from a `Path`.
pub fn strip_windows_verbatim_prefix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let stripped = strip_windows_verbatim_prefix_str(&s);
    if stripped.len() == s.len() {
        p.to_path_buf()
    } else {
        PathBuf::from(stripped)
    }
}

#[cfg(any(windows, test))]
const WINDOWS_LONG_PATH_THRESHOLD_UTF16: usize = 240;

#[cfg(any(windows, test))]
fn is_windows_drive_absolute(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

#[cfg(any(windows, test))]
fn normalize_windows_rel_segments(rest: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split(['\\', '/']) {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts
}

#[cfg(any(windows, test))]
fn normalize_windows_drive_path(raw: &str) -> String {
    let drive = &raw[..2];
    let parts = normalize_windows_rel_segments(&raw[3..]);
    if parts.is_empty() {
        format!(r"{}\", drive)
    } else {
        format!(r"{}\{}", drive, parts.join(r"\"))
    }
}

#[cfg(any(windows, test))]
fn normalize_windows_unc_body(raw_after_prefix: &str) -> Option<String> {
    let mut iter = raw_after_prefix
        .split(['\\', '/'])
        .filter(|s| !s.is_empty());
    let server = iter.next()?;
    let share = iter.next()?;
    let mut parts: Vec<&str> = Vec::new();
    for seg in iter {
        match seg {
            "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        Some(format!(r"{}\{}", server, share))
    } else {
        Some(format!(r"{}\{}\{}", server, share, parts.join(r"\")))
    }
}

#[cfg(any(windows, test))]
fn format_windows_io_path_str(raw: &str) -> Cow<'_, str> {
    if raw.is_empty() || raw.starts_with(r"\\.\") || raw.starts_with("//./") {
        return Cow::Borrowed(raw);
    }

    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\UNC\") || p.eq_ignore_ascii_case("//?/UNC/"))
    {
        if let Some(body) = normalize_windows_unc_body(&raw[8..]) {
            let formatted = format!(r"\\?\UNC\{}", body);
            return if formatted == raw {
                Cow::Borrowed(raw)
            } else {
                Cow::Owned(formatted)
            };
        }
        return Cow::Borrowed(raw);
    }
    if let Some(rest) = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
    {
        let formatted = if is_windows_drive_absolute(rest) {
            format!(r"\\?\{}", normalize_windows_drive_path(rest))
        } else {
            let parts = normalize_windows_rel_segments(rest);
            format!(r"\\?\{}", parts.join(r"\"))
        };
        return if formatted == raw {
            Cow::Borrowed(raw)
        } else {
            Cow::Owned(formatted)
        };
    }

    if is_windows_drive_absolute(raw) {
        let normalized = normalize_windows_drive_path(raw);
        if normalized.encode_utf16().count() >= WINDOWS_LONG_PATH_THRESHOLD_UTF16 {
            return Cow::Owned(format!(r"\\?\{}", normalized));
        }
        return Cow::Borrowed(raw);
    }

    if let Some(rest) = raw.strip_prefix(r"\\").or_else(|| raw.strip_prefix("//")) {
        if let Some(body) = normalize_windows_unc_body(rest) {
            if 2 + body.encode_utf16().count() >= WINDOWS_LONG_PATH_THRESHOLD_UTF16 {
                return Cow::Owned(format!(r"\\?\UNC\{}", body));
            }
        }
        return Cow::Borrowed(raw);
    }

    Cow::Borrowed(raw)
}

/// Converts an absolute Windows drive or UNC path at or above 240 UTF-16 code units
/// (or an existing verbatim path) into a normalized Win32 extended-length path (`\\?\` or
/// `\\?\UNC\`) for filesystem I/O. Zero-cost pass-through on non-Windows targets.
pub fn to_windows_io_path(path: &Path) -> Cow<'_, Path> {
    #[cfg(not(windows))]
    {
        Cow::Borrowed(path)
    }
    #[cfg(windows)]
    {
        let Some(raw) = path.to_str() else {
            return Cow::Borrowed(path);
        };
        if raw.is_empty() || raw.starts_with(r"\\.\") || raw.starts_with("//./") {
            return Cow::Borrowed(path);
        }
        let is_rooted_or_verbatim = raw.starts_with(r"\\?\")
            || raw.starts_with("//?/")
            || is_windows_drive_absolute(raw)
            || raw.starts_with(r"\\")
            || raw.starts_with("//");
        if is_rooted_or_verbatim {
            return match format_windows_io_path_str(raw) {
                Cow::Borrowed(_) => Cow::Borrowed(path),
                Cow::Owned(formatted) => Cow::Owned(PathBuf::from(formatted)),
            };
        }
        if let Ok(cwd) = std::env::current_dir() {
            let joined = strip_windows_verbatim_prefix(&cwd).join(path);
            if let Some(joined_str) = joined.to_str() {
                if let Cow::Owned(formatted) = format_windows_io_path_str(joined_str) {
                    return Cow::Owned(PathBuf::from(formatted));
                }
            }
        }
        Cow::Borrowed(path)
    }
}

/// Canonicalizes `p` and strips any Windows verbatim or device prefix from the result.
#[allow(clippy::disallowed_methods)]
pub fn canonicalize_clean(p: &Path) -> std::io::Result<PathBuf> {
    let io_path = to_windows_io_path(p);
    std::fs::canonicalize(io_path.as_ref()).map(|c| strip_windows_verbatim_prefix(&c))
}

/// Compares two OS path components case-insensitively, optionally stripping Windows trailing dots
/// and spaces on normal path segments.
pub fn component_eq_case_insensitive(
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

/// Returns `true` if `candidate` equals `prefix` or starts with `prefix` under case-insensitive
/// component comparison, after stripping any Windows verbatim/device prefixes.
pub fn path_eq_or_starts_with_case_insensitive(
    candidate: &Path,
    prefix: &Path,
    strip_trailing_dots_spaces: bool,
) -> bool {
    let clean_candidate = strip_windows_verbatim_prefix(candidate);
    let clean_prefix = strip_windows_verbatim_prefix(prefix);
    if clean_prefix.as_os_str().is_empty() {
        return clean_candidate.as_os_str().is_empty();
    }
    let mut cand_comps = clean_candidate.components();
    for pref_comp in clean_prefix.components() {
        let Some(cand_comp) = cand_comps.next() else {
            return false;
        };
        if !component_eq_case_insensitive(cand_comp, pref_comp, strip_trailing_dots_spaces) {
            return false;
        }
    }
    true
}

#[cfg(any(test, windows, target_os = "macos"))]
fn path_eq_case_insensitive(a: &Path, b: &Path, strip_trailing_dots_spaces: bool) -> bool {
    let clean_a = strip_windows_verbatim_prefix(a);
    let clean_b = strip_windows_verbatim_prefix(b);
    let mut comps_a = clean_a.components();
    let mut comps_b = clean_b.components();
    loop {
        match (comps_a.next(), comps_b.next()) {
            (Some(ca), Some(cb)) => {
                if !component_eq_case_insensitive(ca, cb, strip_trailing_dots_spaces) {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

#[cfg(any(test, windows, target_os = "macos"))]
fn path_strictly_within_case_insensitive(
    candidate: &Path,
    ancestor: &Path,
    strip_trailing_dots_spaces: bool,
) -> bool {
    let clean_candidate = strip_windows_verbatim_prefix(candidate);
    let clean_ancestor = strip_windows_verbatim_prefix(ancestor);
    if clean_ancestor.as_os_str().is_empty() {
        return false;
    }
    let mut cand_comps = clean_candidate.components();
    for anc_comp in clean_ancestor.components() {
        let Some(cand_comp) = cand_comps.next() else {
            return false;
        };
        if !component_eq_case_insensitive(cand_comp, anc_comp, strip_trailing_dots_spaces) {
            return false;
        }
    }
    cand_comps.next().is_some()
}

/// Returns `true` if `candidate` equals `prefix` or starts with `prefix`, using platform-aware
/// case sensitivity and normalizing Windows verbatim/device prefixes.
pub fn path_eq_or_starts_with(candidate: &Path, prefix: &Path) -> bool {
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
        let clean_candidate = strip_windows_verbatim_prefix(candidate);
        let clean_prefix = strip_windows_verbatim_prefix(prefix);
        if clean_prefix.as_os_str().is_empty() {
            return clean_candidate.as_os_str().is_empty();
        }
        clean_candidate == clean_prefix || clean_candidate.starts_with(&clean_prefix)
    }
}

/// Returns `true` if `a` and `b` denote the same path under platform-aware case sensitivity,
/// normalizing Windows verbatim/device prefixes before component comparison.
pub fn path_eq(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        path_eq_case_insensitive(a, b, true)
    }
    #[cfg(target_os = "macos")]
    {
        path_eq_case_insensitive(a, b, false)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        strip_windows_verbatim_prefix(a) == strip_windows_verbatim_prefix(b)
    }
}

/// Returns `true` if `candidate` is strictly underneath `ancestor` (never equal to `ancestor`),
/// using platform-aware case sensitivity and normalizing Windows verbatim/device prefixes.
pub fn path_strictly_within(candidate: &Path, ancestor: &Path) -> bool {
    #[cfg(windows)]
    {
        path_strictly_within_case_insensitive(candidate, ancestor, true)
    }
    #[cfg(target_os = "macos")]
    {
        path_strictly_within_case_insensitive(candidate, ancestor, false)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let clean_candidate = strip_windows_verbatim_prefix(candidate);
        let clean_ancestor = strip_windows_verbatim_prefix(ancestor);
        !clean_ancestor.as_os_str().is_empty()
            && clean_candidate.starts_with(&clean_ancestor)
            && clean_candidate != clean_ancestor
    }
}

/// Platform path comparison rules used when building lookup keys for hash-based sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathLookupMode {
    CaseSensitive,
    CaseInsensitive,
    WindowsCaseInsensitive,
}

impl PathLookupMode {
    /// Returns the lookup mode matching `path_eq` semantics for the current target platform.
    pub const fn platform_default() -> Self {
        #[cfg(windows)]
        {
            Self::WindowsCaseInsensitive
        }
        #[cfg(target_os = "macos")]
        {
            Self::CaseInsensitive
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Self::CaseSensitive
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum PathLookupComponent {
    Prefix(OsString),
    RootDir,
    CurDir,
    ParentDir,
    Normal(OsString),
}

/// Normalized path key for hash-based membership checks under a specific `PathLookupMode`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PathLookupKey(Vec<PathLookupComponent>);

/// Builds a normalized lookup key for `path` under the specified `mode`, matching `path_eq` rules:
/// strips Windows verbatim/device prefixes on all modes, folds case on Windows/macOS, and trims
/// trailing dots and spaces on Windows path components.
pub fn path_lookup_key_for_mode(path: &Path, mode: PathLookupMode) -> PathLookupKey {
    let clean = strip_windows_verbatim_prefix(path);
    let normalized_path = if matches!(mode, PathLookupMode::WindowsCaseInsensitive) {
        #[cfg(windows)]
        {
            clean
        }
        #[cfg(not(windows))]
        {
            let raw = clean.to_string_lossy();
            if raw.contains('\\') {
                PathBuf::from(raw.replace('\\', "/"))
            } else {
                clean
            }
        }
    } else {
        clean
    };

    let components = normalized_path
        .components()
        .map(|comp| match comp {
            Component::RootDir => PathLookupComponent::RootDir,
            Component::CurDir => PathLookupComponent::CurDir,
            Component::ParentDir => PathLookupComponent::ParentDir,
            Component::Prefix(p) => match mode {
                PathLookupMode::CaseSensitive => {
                    PathLookupComponent::Prefix(p.as_os_str().to_os_string())
                }
                PathLookupMode::CaseInsensitive => PathLookupComponent::Prefix(OsString::from(
                    p.as_os_str().to_string_lossy().to_lowercase(),
                )),
                PathLookupMode::WindowsCaseInsensitive => {
                    PathLookupComponent::Prefix(OsString::from(
                        p.as_os_str()
                            .to_string_lossy()
                            .replace('\\', "/")
                            .to_lowercase(),
                    ))
                }
            },
            Component::Normal(n) => match mode {
                PathLookupMode::CaseSensitive => PathLookupComponent::Normal(n.to_os_string()),
                PathLookupMode::CaseInsensitive => {
                    PathLookupComponent::Normal(OsString::from(n.to_string_lossy().to_lowercase()))
                }
                PathLookupMode::WindowsCaseInsensitive => {
                    let s = n.to_string_lossy();
                    let trimmed = s.trim_end_matches(['.', ' ']);
                    PathLookupComponent::Normal(OsString::from(trimmed.to_lowercase()))
                }
            },
        })
        .collect();

    PathLookupKey(components)
}

/// Builds a normalized lookup key for `path` using the current platform's `PathLookupMode`.
pub fn path_lookup_key(path: &Path) -> PathLookupKey {
    path_lookup_key_for_mode(path, PathLookupMode::platform_default())
}

/// Hash-backed path membership set using platform-aware normalization keys.
#[derive(Debug, Clone)]
pub struct PathLookupSet {
    mode: PathLookupMode,
    keys: HashSet<PathLookupKey>,
}

impl Default for PathLookupSet {
    fn default() -> Self {
        Self::new()
    }
}

impl PathLookupSet {
    /// Creates an empty lookup set using the current platform's default path lookup mode.
    pub fn new() -> Self {
        Self::with_mode(PathLookupMode::platform_default())
    }

    /// Creates an empty lookup set using an explicit `PathLookupMode`.
    pub fn with_mode(mode: PathLookupMode) -> Self {
        Self {
            mode,
            keys: HashSet::new(),
        }
    }

    /// Returns the normalization mode active on this lookup set.
    pub fn mode(&self) -> PathLookupMode {
        self.mode
    }

    /// Inserts a path into the set, returning `true` if its normalized key was not present.
    pub fn insert(&mut self, path: impl AsRef<Path>) -> bool {
        self.keys
            .insert(path_lookup_key_for_mode(path.as_ref(), self.mode))
    }

    /// Returns `true` if the set contains a path with the same normalized key.
    pub fn contains(&self, path: impl AsRef<Path>) -> bool {
        self.keys
            .contains(&path_lookup_key_for_mode(path.as_ref(), self.mode))
    }

    /// Returns the number of distinct normalized path keys in the set.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Returns `true` if the set contains no keys.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Merges all normalized keys from another set created with the same mode.
    pub fn extend_from(&mut self, other: Self) {
        debug_assert_eq!(self.mode, other.mode);
        self.keys.extend(other.keys);
    }
}

impl<P: AsRef<Path>> FromIterator<P> for PathLookupSet {
    fn from_iter<T: IntoIterator<Item = P>>(iter: T) -> Self {
        let mut set = Self::new();
        for item in iter {
            set.insert(item);
        }
        set
    }
}

impl<P: AsRef<Path>> Extend<P> for PathLookupSet {
    fn extend<T: IntoIterator<Item = P>>(&mut self, iter: T) {
        for item in iter {
            self.insert(item);
        }
    }
}

/// Returns `true` if `seg` is a Windows reserved DOS device name
/// (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9`), case-insensitively,
/// either bare or followed by an extension (e.g. `CON`, `NUL.txt`, `lpt1.mkv`).
pub fn is_windows_reserved_device_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or("").trim_end_matches(' ');
    if stem.is_empty() || stem.len() > 4 {
        return false;
    }
    let bytes = stem.as_bytes();
    match bytes.len() {
        3 => {
            stem.eq_ignore_ascii_case("CON")
                || stem.eq_ignore_ascii_case("PRN")
                || stem.eq_ignore_ascii_case("AUX")
                || stem.eq_ignore_ascii_case("NUL")
        }
        4 => {
            (b'1'..=b'9').contains(&bytes[3])
                && (stem[..3].eq_ignore_ascii_case("COM") || stem[..3].eq_ignore_ascii_case("LPT"))
        }
        _ => false,
    }
}

/// Sanitizes a single path segment for Windows NTFS local filesystems:
/// - Maps NTFS-illegal characters (`:*?"<>|`) to Rclone-compatible full-width Unicode equivalents
/// - Replaces trailing `.` with `\u{FF0E}` and trailing `' '` with `\u{2420}` so Win32 never strips them
/// - Neutralizes Windows reserved DOS device names by prefixing `_`
pub fn sanitize_windows_local_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for ch in seg.chars() {
        match ch {
            ':' => out.push('\u{FF1A}'),
            '*' => out.push('\u{FF0A}'),
            '?' => out.push('\u{FF1F}'),
            '"' => out.push('\u{FF02}'),
            '<' => out.push('\u{FF1C}'),
            '>' => out.push('\u{FF1E}'),
            '|' => out.push('\u{FF5C}'),
            c => out.push(c),
        }
    }

    let trimmed_len = out.trim_end_matches(['.', ' ']).len();
    if trimmed_len < out.len() {
        let trailing: String = out[trimmed_len..]
            .chars()
            .map(|c| if c == '.' { '\u{FF0E}' } else { '\u{2420}' })
            .collect();
        out.truncate(trimmed_len);
        out.push_str(&trailing);
    }

    if is_windows_reserved_device_name(&out) {
        out.insert(0, '_');
    }

    out
}

/// Applies platform-specific local filesystem segment sanitization.
/// On Windows, transforms NTFS-illegal characters, trailing dots/spaces, and reserved DOS device names.
/// On Linux and macOS, returns `seg` unchanged.
pub fn sanitize_local_segment(seg: &str) -> Cow<'_, str> {
    #[cfg(windows)]
    {
        let sanitized = sanitize_windows_local_segment(seg);
        if sanitized == seg {
            Cow::Borrowed(seg)
        } else {
            Cow::Owned(sanitized)
        }
    }
    #[cfg(not(windows))]
    {
        Cow::Borrowed(seg)
    }
}

/// Sanitizes each slash-separated segment of a relative path for Windows NTFS local filesystems.
pub fn sanitize_windows_local_rel_path(rel: &str) -> String {
    rel.split(['/', '\\'])
        .map(|seg| {
            if seg.is_empty() {
                String::new()
            } else {
                sanitize_windows_local_segment(seg)
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Returns `true` if `seg` could be the output of Windows local-segment sanitization
/// and therefore needs fallback matching against unsanitized Drive node names.
pub fn segment_needs_windows_sanitize_fallback(seg: &str) -> bool {
    seg.contains([
        '\u{FF1A}', '\u{FF0A}', '\u{FF1F}', '\u{FF02}', '\u{FF1C}', '\u{FF1E}', '\u{FF5C}',
        '\u{FF0E}', '\u{2420}',
    ]) || seg
        .strip_prefix('_')
        .is_some_and(is_windows_reserved_device_name)
}

/// Safely joins a relative path under `base`, rejecting traversal (`..`), current-dir (`.`),
/// absolute/root/prefix components, NUL bytes, and symlink escapes.
pub fn join_rel_path(base: &Path, rel: &str) -> Result<PathBuf> {
    crate::strm::safe_join_under_root(base, rel)
}

fn is_windows_drive_prefix_str(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Structural root classification for a forward-slash-normalized path string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashPathRoot<'a> {
    /// POSIX root `/` with the remainder after all leading slashes.
    Posix { rest: &'a str },
    /// Windows drive root such as `C:/` or `C:/Media` (`drive` is `"C:"`, `rest` is after leading slashes).
    WindowsDrive { drive: &'a str, rest: &'a str },
    /// Windows drive-relative path such as `C:` or `C:foo/bar`.
    WindowsDriveRelative { drive: &'a str, rest: &'a str },
    /// Windows UNC root such as `//server/share` or `//server/share/Movies`.
    Unc {
        root: &'a str,
        server: &'a str,
        share: &'a str,
        rest: &'a str,
    },
    /// Relative path with no root prefix (e.g. `Movies/2024`, `Re:Zero`, `""`).
    Relative { rest: &'a str },
}

/// Classifies the root of a forward-slash path string into POSIX root, Windows drive root,
/// Windows drive-relative, UNC (`//server/share`), or relative.
pub fn classify_slash_path_root(path: &str) -> SlashPathRoot<'_> {
    if let Some(after_unc) = path.strip_prefix("//") {
        if !after_unc.starts_with('/') {
            if let Some(server_end) = after_unc.find('/') {
                let server = &after_unc[..server_end];
                let after_server = &after_unc[server_end + 1..];
                if !server.is_empty() && !after_server.starts_with('/') {
                    let (share, rest) = match after_server.find('/') {
                        Some(share_end) => (
                            &after_server[..share_end],
                            after_server[share_end + 1..].trim_start_matches('/'),
                        ),
                        None => (after_server, ""),
                    };
                    if !share.is_empty() {
                        let root_len = 2 + server.len() + 1 + share.len();
                        return SlashPathRoot::Unc {
                            root: &path[..root_len],
                            server,
                            share,
                            rest,
                        };
                    }
                }
            }
        }
        return SlashPathRoot::Posix {
            rest: path.trim_start_matches('/'),
        };
    }

    if path.starts_with('/') {
        return SlashPathRoot::Posix {
            rest: path.trim_start_matches('/'),
        };
    }

    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = &path[..2];
        let after = &path[2..];
        if let Some(after_slash) = after.strip_prefix('/') {
            return SlashPathRoot::WindowsDrive {
                drive,
                rest: after_slash.trim_start_matches('/'),
            };
        }
        return SlashPathRoot::WindowsDriveRelative { drive, rest: after };
    }

    SlashPathRoot::Relative { rest: path }
}

/// Returns `true` if `raw` represents an absolute POSIX, Windows drive-rooted, or UNC path
/// (after stripping any Windows verbatim/device prefix and normalizing backslashes).
/// Relative names containing colons (e.g. `Re:Zero`) and drive-relative paths (`C:foo`) return `false`.
pub fn is_absolute_path_str(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let stripped = strip_windows_verbatim_prefix_str(trimmed);
    let slash_path = if stripped.as_bytes().contains(&b'\\') {
        Cow::Owned(stripped.replace('\\', "/"))
    } else {
        Cow::Borrowed(stripped.as_str())
    };
    matches!(
        classify_slash_path_root(&slash_path),
        SlashPathRoot::Posix { .. }
            | SlashPathRoot::WindowsDrive { .. }
            | SlashPathRoot::Unc { .. }
    )
}

/// Returns the parent directory of `path` using pure POSIX `/` separator semantics
/// regardless of the host operating system.
pub fn posix_parent_dir(path: &str) -> String {
    let replaced: Cow<'_, str> = if path.as_bytes().contains(&b'\\') {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    };
    let mut s = replaced.as_ref().trim_end_matches('/');
    while let Some(prefix) = s.strip_suffix("/.") {
        s = prefix.trim_end_matches('/');
    }
    if s.is_empty() {
        return "/".to_string();
    }
    match s.rfind('/') {
        Some(idx) => {
            let parent = s[..idx].trim_end_matches('/');
            if parent.is_empty() {
                "/".to_string()
            } else {
                parent.to_string()
            }
        }
        None => String::new(),
    }
}

/// Normalizes slashes to `/` and trims whitespace and trailing slashes (preserving `"/"` for POSIX
/// root and `"C:/"` for Windows drive roots) without allocating when `p` contains no backslashes.
pub fn norm_slash_path_cow(p: &str) -> Cow<'_, str> {
    let raw = p.trim();
    if raw.is_empty() {
        return Cow::Borrowed("");
    }
    if !raw.as_bytes().contains(&b'\\') {
        let trimmed = raw.trim_end_matches('/');
        if trimmed.is_empty() {
            return Cow::Borrowed("/");
        }
        if is_windows_drive_prefix_str(trimmed) && raw.len() > trimmed.len() {
            return Cow::Borrowed(&raw[..3]);
        }
        return Cow::Borrowed(trimmed);
    }
    let mut replaced = raw.replace('\\', "/");
    let trimmed_len = replaced.trim_end_matches('/').len();
    if trimmed_len == 0 {
        return Cow::Borrowed("/");
    }
    if trimmed_len == 2 && replaced.len() > 2 && is_windows_drive_prefix_str(&replaced[..2]) {
        replaced.truncate(3);
        return Cow::Owned(replaced);
    }
    replaced.truncate(trimmed_len);
    Cow::Owned(replaced)
}

/// Normalizes slashes to `/` and trims trailing slashes (preserving `"/"` for POSIX root
/// and `"C:/"` for Windows drive roots).
pub fn norm_slash_path(p: &str) -> String {
    norm_slash_path_cow(p).into_owned()
}

/// Returns the parent directory of a slash-normalized path while preserving POSIX `/`,
/// Windows drive roots (`C:/`), and UNC roots (`//server/share`).
pub fn parent_slash_path(p: &str) -> String {
    let norm = norm_slash_path(p);
    if norm.is_empty() {
        return "/".to_string();
    }
    match classify_slash_path_root(&norm) {
        SlashPathRoot::Posix { .. } => {
            if norm == "/" {
                return "/".to_string();
            }
            match norm.rfind('/') {
                Some(0) => "/".to_string(),
                Some(idx) => norm[..idx].to_string(),
                None => String::new(),
            }
        }
        SlashPathRoot::WindowsDrive { drive, rest } => {
            if rest.is_empty() {
                return format!("{}/", drive);
            }
            match norm.rfind('/') {
                Some(idx) if idx <= 2 => format!("{}/", drive),
                Some(idx) => norm[..idx].to_string(),
                None => format!("{}/", drive),
            }
        }
        SlashPathRoot::Unc { root, rest, .. } => {
            if rest.is_empty() {
                return root.to_string();
            }
            match norm.rfind('/') {
                Some(idx) if idx >= root.len() => norm[..idx].to_string(),
                _ => root.to_string(),
            }
        }
        SlashPathRoot::WindowsDriveRelative { .. } | SlashPathRoot::Relative { .. } => {
            match norm.rfind('/') {
                Some(idx) => norm[..idx].to_string(),
                None => String::new(),
            }
        }
    }
}

/// Returns `true` if already-normalized `child` is strictly underneath already-normalized `ancestor`.
pub fn is_strict_descendant_normalized(child: &str, ancestor: &str) -> bool {
    if child.is_empty() || ancestor.is_empty() || child == ancestor {
        return false;
    }
    if ancestor == "/" {
        return child.starts_with('/') && child.len() > 1;
    }
    if is_windows_drive_prefix_str(ancestor) {
        return false;
    }
    if ancestor.ends_with('/') {
        return child.len() > ancestor.len() && child.starts_with(ancestor);
    }
    child.len() > ancestor.len()
        && child.starts_with(ancestor)
        && child.as_bytes()[ancestor.len()] == b'/'
}

/// Returns `true` if `child` is strictly underneath `ancestor` after slash normalization.
pub fn is_strict_descendant_path(child: &str, ancestor: &str) -> bool {
    let c = norm_slash_path_cow(child);
    let a = norm_slash_path_cow(ancestor);
    is_strict_descendant_normalized(&c, &a)
}

/// Normalizes slashes to `/` and trims only leading/trailing `/` while preserving
/// segment whitespace (e.g. Google Drive folder names with leading or trailing spaces).
fn norm_relative_slash_path_cow(p: &str) -> Cow<'_, str> {
    if !p.as_bytes().contains(&b'\\') {
        return Cow::Borrowed(p.trim_matches('/'));
    }
    let replaced = p.replace('\\', "/");
    let trimmed = replaced.trim_matches('/');
    if trimmed.is_empty() {
        Cow::Borrowed("")
    } else if trimmed.len() == replaced.len() {
        Cow::Owned(replaced)
    } else {
        Cow::Owned(trimmed.to_string())
    }
}

/// Hash-indexed set of normalized directory ancestors for `O(depth)` prefix pruning.
///
/// Supports standard slash-rooted paths (root `"/"`) and Rclone relative paths (root `""`).
#[derive(Debug, Clone, Default)]
pub struct AncestorPrefixSet {
    ancestors: HashSet<String>,
    has_root: bool,
    relative_root: bool,
}

impl AncestorPrefixSet {
    /// Creates an ancestor set for standard slash-rooted paths where `"/"` is the root.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an ancestor set for Rclone relative paths where `""` is the root.
    pub fn new_relative_root() -> Self {
        Self {
            ancestors: HashSet::new(),
            has_root: false,
            relative_root: true,
        }
    }

    /// Returns `true` if no ancestors (including the root) have been inserted.
    pub fn is_empty(&self) -> bool {
        !self.has_root && self.ancestors.is_empty()
    }

    /// Normalizes and records `path` as an ancestor prefix.
    pub fn insert(&mut self, path: &str) {
        if self.relative_root {
            let rel = norm_relative_slash_path_cow(path);
            if rel.is_empty() {
                self.has_root = true;
            } else if !self.ancestors.contains(rel.as_ref()) {
                self.ancestors.insert(rel.into_owned());
            }
            return;
        }
        let norm = norm_slash_path_cow(path);
        if norm.is_empty() {
            return;
        }
        if norm == "/" {
            self.has_root = true;
        } else if !self.ancestors.contains(norm.as_ref()) {
            self.ancestors.insert(norm.into_owned());
        }
    }

    /// Returns `true` if any inserted ancestor is a strict ancestor of `path`.
    pub fn has_strict_ancestor(&self, path: &str) -> bool {
        if self.is_empty() {
            return false;
        }
        if self.relative_root {
            let rel = norm_relative_slash_path_cow(path);
            if rel.is_empty() {
                return false;
            }
            if self.has_root {
                return true;
            }
            return self.probe_slash_prefixes(&rel);
        }
        let norm = norm_slash_path_cow(path);
        self.has_strict_ancestor_norm(&norm)
    }

    /// Returns `true` if `path` itself or any strict ancestor of `path` is in the set.
    pub fn has_ancestor_or_self(&self, path: &str) -> bool {
        if self.is_empty() {
            return false;
        }
        if self.relative_root {
            let rel = norm_relative_slash_path_cow(path);
            if rel.is_empty() {
                return self.has_root;
            }
            if self.has_root || self.ancestors.contains(rel.as_ref()) {
                return true;
            }
            return self.probe_slash_prefixes(&rel);
        }
        let norm = norm_slash_path_cow(path);
        if norm.is_empty() {
            return false;
        }
        if norm == "/" {
            return self.has_root;
        }
        if self.ancestors.contains(norm.as_ref()) {
            return true;
        }
        self.has_strict_ancestor_norm(&norm)
    }

    fn has_strict_ancestor_norm(&self, norm: &str) -> bool {
        if norm.is_empty() {
            return false;
        }
        if self.has_root && norm.starts_with('/') && norm.len() > 1 {
            return true;
        }
        self.probe_slash_prefixes(norm)
    }

    fn probe_slash_prefixes(&self, s: &str) -> bool {
        if self.ancestors.is_empty() {
            return false;
        }
        for (idx, &b) in s.as_bytes().iter().enumerate() {
            if b != b'/' || idx == 0 {
                continue;
            }
            if !self.relative_root && idx == 2 && is_windows_drive_prefix_str(&s[..2]) {
                if s.len() > 3 && self.ancestors.contains(&s[..3]) {
                    return true;
                }
                continue;
            }
            if self.ancestors.contains(&s[..idx]) {
                return true;
            }
        }
        false
    }
}

pub const ATOMIC_TMP_FILE_PREFIX: &str = ".sfm_";
pub const LEGACY_ATOMIC_TMP_FILE_PREFIX: &str = ".strmflow_meta_";
pub const ATOMIC_TMP_FILE_SUFFIX: &str = ".tmp";
pub(crate) const ATOMIC_COPY_CHUNK_BYTES: usize = 256 * 1024;

/// Generates a compact 10-hex-character lowercase token from a fresh v4 UUID
/// to keep temporary and staging filenames short on Windows MAX_PATH / NTFS.
pub fn compact_temp_token() -> String {
    let bytes = Uuid::new_v4().into_bytes();
    format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4]
    )
}

fn non_empty_parent(path: &Path) -> Option<&Path> {
    path.parent().filter(|p| !p.as_os_str().is_empty())
}

#[cfg(unix)]
fn sync_parent_dir(dst: &Path) {
    let parent = non_empty_parent(dst).unwrap_or_else(|| Path::new("."));
    if let Ok(dir) = std::fs::File::open(parent) {
        let _ = dir.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent_dir(_dst: &Path) {}

#[cfg(windows)]
fn is_windows_retryable_rename_err(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

pub fn unique_sibling_tmp_path(dst: &Path) -> PathBuf {
    let parent = non_empty_parent(dst).unwrap_or_else(|| Path::new("."));
    parent.join(format!(
        "{}{}{}",
        ATOMIC_TMP_FILE_PREFIX,
        compact_temp_token(),
        ATOMIC_TMP_FILE_SUFFIX
    ))
}

pub fn replace_file_atomically(tmp_path: &Path, dst: &Path) -> std::io::Result<()> {
    let io_tmp = to_windows_io_path(tmp_path);
    let io_dst = to_windows_io_path(dst);
    match std::fs::rename(io_tmp.as_ref(), io_dst.as_ref()) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            #[cfg(windows)]
            {
                if std::fs::symlink_metadata(io_dst.as_ref()).is_ok_and(|m| m.is_dir()) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::IsADirectory,
                        "destination path is a directory",
                    ));
                }
                let mut last_err = first_err;
                let retryable = is_windows_retryable_rename_err(&last_err)
                    || std::fs::symlink_metadata(io_dst.as_ref()).is_ok();
                if retryable {
                    for delay_ms in [10u64, 20, 40, 80, 100] {
                        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                        match std::fs::rename(io_tmp.as_ref(), io_dst.as_ref()) {
                            Ok(()) => return Ok(()),
                            Err(err) => {
                                last_err = err;
                                if !is_windows_retryable_rename_err(&last_err)
                                    && std::fs::symlink_metadata(io_dst.as_ref()).is_err()
                                {
                                    break;
                                }
                            }
                        }
                    }
                }
                Err(last_err)
            }
            #[cfg(not(windows))]
            {
                Err(first_err)
            }
        }
    }
}

/// Copies inherited Unix permission bits and non-root ownership from `parent` onto a freshly
/// created directory `dir` (best-effort; non-fatal on non-root or FUSE/SMB/FAT filesystems).
///
/// The resulting mode unions `dir`'s current mode (reflecting process `umask`) with `parent`'s
/// mode so explicit `UMASK` settings and permissive media parents (e.g. `0777`, `0775`, `2775`)
/// compose cleanly without weakening private directories.
#[cfg(unix)]
pub fn sync_dir_perms_from_parent(dir: &Path, parent: &Path) {
    use std::os::unix::fs::{lchown, MetadataExt, PermissionsExt};

    let Ok(parent_meta) = std::fs::metadata(parent) else {
        return;
    };
    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else {
        return;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return;
    }

    let parent_uid = parent_meta.uid();
    let parent_gid = parent_meta.gid();
    if (parent_uid != 0 || parent_gid != 0)
        && (dir_meta.uid() != parent_uid || dir_meta.gid() != parent_gid)
    {
        let _ = lchown(dir, Some(parent_uid), Some(parent_gid));
    }

    let created_mode = dir_meta.mode() & 0o2777;
    let inherited_mode = parent_meta.mode() & 0o2777;
    let target_mode = created_mode | inherited_mode | 0o0700;
    if target_mode != (dir_meta.mode() & 0o7777) || (inherited_mode & 0o2000) != 0 {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(target_mode));
    }
}

#[cfg(not(unix))]
pub fn sync_dir_perms_from_parent(_dir: &Path, _parent: &Path) {}

/// Aligns an already-open freshly created file handle's Unix permissions and non-root ownership
/// with `parent` before atomic rename into place (fd-based, immune to symlink races).
#[cfg(unix)]
pub fn sync_file_perms_from_parent(file: &std::fs::File, parent: &Path) {
    use std::os::unix::fs::{fchown, MetadataExt, PermissionsExt};

    let Ok(parent_meta) = std::fs::metadata(parent) else {
        return;
    };
    let Ok(file_meta) = file.metadata() else {
        return;
    };

    let parent_uid = parent_meta.uid();
    let parent_gid = parent_meta.gid();
    if (parent_uid != 0 || parent_gid != 0)
        && (file_meta.uid() != parent_uid || file_meta.gid() != parent_gid)
    {
        let _ = fchown(file, Some(parent_uid), Some(parent_gid));
    }

    let created_mode = file_meta.mode() & 0o0666;
    let inherited_mode = parent_meta.mode() & 0o0666;
    let target_mode = created_mode | inherited_mode | 0o0600;
    if target_mode != (file_meta.mode() & 0o7777) {
        let _ = file.set_permissions(std::fs::Permissions::from_mode(target_mode));
    }
}

#[cfg(not(unix))]
pub fn sync_file_perms_from_parent(_file: &std::fs::File, _parent: &Path) {}

/// Best-effort alignment of a private staged regular file's Unix permissions and non-root
/// ownership with `dst_parent` before renaming it into `dst_parent`.
#[cfg(unix)]
pub fn sync_file_path_perms_from_parent(file_path: &Path, dst_parent: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(file_path) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return;
    }
    if let Ok(file) = std::fs::File::open(file_path) {
        sync_file_perms_from_parent(&file, dst_parent);
    }
}

#[cfg(not(unix))]
pub fn sync_file_path_perms_from_parent(_file_path: &Path, _dst_parent: &Path) {}

/// Creates `path` and any missing parent directories, inheriting the nearest existing ancestor
/// directory's Unix permission bits (unioned with the process `umask`) and non-root `uid:gid`
/// onto every newly created directory.
pub fn create_dir_all_inheriting_perms(path: &Path) -> std::io::Result<()> {
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(to_windows_io_path(path))
    }
    #[cfg(unix)]
    {
        if path.as_os_str().is_empty() {
            return Ok(());
        }
        if let Ok(meta) = std::fs::metadata(path) {
            if meta.is_dir() {
                return Ok(());
            }
            return std::fs::create_dir_all(path);
        }

        let mut missing: Vec<OsString> = Vec::new();
        let mut cur = path;
        let anchor: PathBuf = loop {
            if cur.as_os_str().is_empty() {
                break PathBuf::from(".");
            }
            if let Ok(meta) = std::fs::metadata(cur) {
                if meta.is_dir() {
                    break cur.to_path_buf();
                }
                return std::fs::create_dir_all(path);
            }
            match (cur.file_name(), cur.parent()) {
                (Some(name), Some(parent)) => {
                    missing.push(name.to_os_string());
                    cur = parent;
                }
                _ => return std::fs::create_dir_all(path),
            }
        };

        let mut built = anchor.clone();
        for seg in missing.into_iter().rev() {
            built.push(&seg);
            match std::fs::create_dir(&built) {
                Ok(()) => {
                    sync_dir_perms_from_parent(&built, &anchor);
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !std::fs::metadata(&built).is_ok_and(|m| m.is_dir()) {
                        return Err(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

/// Async wrapper around [`create_dir_all_inheriting_perms`] that avoids blocking Tokio workers.
pub async fn create_dir_all_inheriting_perms_async(path: &Path) -> std::io::Result<()> {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || create_dir_all_inheriting_perms(&owned))
        .await
        .map_err(std::io::Error::other)?
}

fn atomic_write_file_inner(dst: &Path, bytes: &[u8], sync: bool) -> Result<()> {
    let parent_dir = non_empty_parent(dst);
    if let Some(p) = parent_dir {
        create_dir_all_inheriting_perms(p)?;
    }
    let tmp_path = unique_sibling_tmp_path(dst);
    let io_tmp = to_windows_io_path(&tmp_path);
    let res = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(io_tmp.as_ref())?;
        file.write_all(bytes)?;
        file.flush()?;
        if sync {
            file.sync_all()?;
        }
        if let Some(p) = parent_dir {
            sync_file_perms_from_parent(&file, p);
        }
        drop(file);
        replace_file_atomically(&tmp_path, dst)?;
        if sync {
            sync_parent_dir(dst);
        }
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(io_tmp.as_ref());
    }
    res?;
    Ok(())
}

pub fn atomic_write_file(dst: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_file_inner(dst, bytes, false)
}

/// Atomically writes `bytes` to `dst` via a freshly created sibling temp file, fsyncing the
/// file (and parent directory on Unix) before/after rename for crash-recovery durability.
pub fn atomic_write_file_synced(dst: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_file_inner(dst, bytes, true)
}

pub fn atomic_copy_file(src: &Path, dst: &Path, ctrl: Option<&JobControl>) -> Result<()> {
    if ctrl.is_some_and(JobControl::is_cancelled) {
        anyhow::bail!("任务已取消");
    }
    let parent_dir = non_empty_parent(dst);
    if let Some(p) = parent_dir {
        create_dir_all_inheriting_perms(p)?;
    }
    let tmp_path = unique_sibling_tmp_path(dst);
    let io_src = to_windows_io_path(src);
    let io_tmp = to_windows_io_path(&tmp_path);
    let res = (|| -> std::io::Result<()> {
        let mut reader = std::fs::File::open(io_src.as_ref())?;
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(io_tmp.as_ref())?;
        let mut buf = vec![0u8; ATOMIC_COPY_CHUNK_BYTES];
        loop {
            if ctrl.is_some_and(JobControl::is_cancelled) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "任务已取消",
                ));
            }
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
        }
        writer.flush()?;
        if let Some(p) = parent_dir {
            sync_file_perms_from_parent(&writer, p);
        }
        drop(writer);
        if ctrl.is_some_and(JobControl::is_cancelled) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "任务已取消",
            ));
        }
        replace_file_atomically(&tmp_path, dst)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(io_tmp.as_ref());
    }
    res?;
    Ok(())
}

/// Copies `src` to `dst` via a sibling temporary file without ever overwriting an existing `dst`.
pub fn atomic_copy_file_no_clobber(src: &Path, dst: &Path) -> std::io::Result<()> {
    atomic_copy_file_no_clobber_cancellable(src, dst, || false)
}

/// Copies `src` to `dst` in `ATOMIC_COPY_CHUNK_BYTES` chunks via a sibling temporary file
/// without ever overwriting an existing `dst`, checking `is_cancelled` before each chunk
/// and cleaning up the temporary file on cancellation or error.
pub fn atomic_copy_file_no_clobber_cancellable<F>(
    src: &Path,
    dst: &Path,
    mut is_cancelled: F,
) -> std::io::Result<()>
where
    F: FnMut() -> bool,
{
    if is_cancelled() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "operation cancelled",
        ));
    }
    if std::fs::symlink_metadata(to_windows_io_path(dst)).is_ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "destination already exists",
        ));
    }
    let parent_dir = non_empty_parent(dst);
    if let Some(p) = parent_dir {
        create_dir_all_inheriting_perms(p)?;
    }
    let tmp_path = unique_sibling_tmp_path(dst);
    let io_src = to_windows_io_path(src);
    let io_tmp = to_windows_io_path(&tmp_path);
    let res = (|| -> std::io::Result<()> {
        let mut reader = std::fs::File::open(io_src.as_ref())?;
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(io_tmp.as_ref())?;
        let mut buf = vec![0u8; ATOMIC_COPY_CHUNK_BYTES];
        loop {
            if is_cancelled() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "operation cancelled",
                ));
            }
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            };
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
        }
        writer.flush()?;
        if let Some(p) = parent_dir {
            sync_file_perms_from_parent(&writer, p);
        }
        drop(writer);
        if is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "operation cancelled",
            ));
        }
        promote_temp_file_no_clobber(&tmp_path, dst)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(io_tmp.as_ref());
    }
    res
}

fn promote_temp_file_no_clobber(tmp_path: &Path, dst: &Path) -> std::io::Result<()> {
    let io_tmp = to_windows_io_path(tmp_path);
    let io_dst = to_windows_io_path(dst);
    #[cfg(unix)]
    {
        match std::fs::hard_link(io_tmp.as_ref(), io_dst.as_ref()) {
            Ok(()) => {
                let _ = std::fs::remove_file(io_tmp.as_ref());
                Ok(())
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(err),
            Err(_) => {
                if std::fs::symlink_metadata(io_dst.as_ref()).is_ok() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        "destination already exists",
                    ));
                }
                std::fs::rename(io_tmp.as_ref(), io_dst.as_ref())
            }
        }
    }
    #[cfg(not(unix))]
    {
        if std::fs::symlink_metadata(io_dst.as_ref()).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "destination already exists",
            ));
        }
        std::fs::rename(io_tmp.as_ref(), io_dst.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_norm_slash_path() {
        assert_eq!(norm_slash_path(""), "");
        assert_eq!(norm_slash_path("   "), "");
        assert_eq!(norm_slash_path("/"), "/");
        assert_eq!(norm_slash_path("///"), "/");
        assert_eq!(
            norm_slash_path(r"\\Media\Anime\Season 1\"),
            "//Media/Anime/Season 1"
        );
        assert_eq!(norm_slash_path("/Media/Movies/"), "/Media/Movies");
        assert_eq!(norm_slash_path("Movies/2024/"), "Movies/2024");
    }

    #[test]
    fn test_parent_slash_path() {
        assert_eq!(parent_slash_path(""), "/");
        assert_eq!(parent_slash_path("/"), "/");
        assert_eq!(parent_slash_path("/Media"), "/");
        assert_eq!(parent_slash_path("/Media/Anime/S01"), "/Media/Anime");
        assert_eq!(parent_slash_path(r"\Media\Anime\S01\"), "/Media/Anime");
        assert_eq!(parent_slash_path("relative_leaf"), "");
    }

    #[test]
    fn test_is_strict_descendant_path() {
        assert!(is_strict_descendant_path("/Media/Anime/Ep1.strm", "/Media"));
        assert!(is_strict_descendant_path("/Media/Anime", "/"));
        assert!(!is_strict_descendant_path("/", "/"));
        assert!(!is_strict_descendant_path("/Media", "/Media"));
        assert!(!is_strict_descendant_path("/Media2/Anime", "/Media"));
        assert!(!is_strict_descendant_path("", "/Media"));
        assert!(!is_strict_descendant_path("/Media/Anime", ""));
        assert!(is_strict_descendant_path(
            r"\\Media\Anime\Season 1\",
            r"\\Media\Anime"
        ));
        assert!(is_strict_descendant_path("//Media/Anime/S01", "//Media"));
        assert!(is_strict_descendant_path("//Media/Anime", "/"));
        assert!(!is_strict_descendant_path("Media/Anime", "/"));
        assert!(!is_strict_descendant_path("/Media/", r"\Media\"));
    }

    #[test]
    fn test_norm_slash_path_cow_zero_alloc_and_backslashes() {
        assert!(matches!(norm_slash_path_cow(""), Cow::Borrowed("")));
        assert!(matches!(norm_slash_path_cow("   "), Cow::Borrowed("")));
        assert!(matches!(norm_slash_path_cow("/"), Cow::Borrowed("/")));
        assert!(matches!(norm_slash_path_cow("///"), Cow::Borrowed("/")));
        assert!(matches!(
            norm_slash_path_cow(" /Media/Movies/ "),
            Cow::Borrowed("/Media/Movies")
        ));
        assert!(matches!(
            norm_slash_path_cow("Movies/2024/"),
            Cow::Borrowed("Movies/2024")
        ));
        assert!(matches!(norm_slash_path_cow(r"\"), Cow::Borrowed("/")));
        assert!(matches!(norm_slash_path_cow(r"\\\"), Cow::Borrowed("/")));
        assert_eq!(
            norm_slash_path_cow(r"\\Media\Anime\Season 1\").as_ref(),
            "//Media/Anime/Season 1"
        );
    }

    #[test]
    fn test_is_strict_descendant_normalized_edge_cases() {
        assert!(is_strict_descendant_normalized("/Media/Anime", "/Media"));
        assert!(is_strict_descendant_normalized("/Media", "/"));
        assert!(is_strict_descendant_normalized("//Media/Anime", "/"));
        assert!(is_strict_descendant_normalized("//Media/Anime", "//Media"));
        assert!(!is_strict_descendant_normalized("/", "/"));
        assert!(!is_strict_descendant_normalized("/Media", "/Media"));
        assert!(!is_strict_descendant_normalized("/Media2/Anime", "/Media"));
        assert!(!is_strict_descendant_normalized("Media/Anime", "/"));
        assert!(!is_strict_descendant_normalized("", "/Media"));
        assert!(!is_strict_descendant_normalized("/Media", ""));
    }

    #[test]
    fn test_ancestor_prefix_set_standard_edge_cases() {
        let mut set = AncestorPrefixSet::new();
        assert!(set.is_empty());
        assert!(!set.has_strict_ancestor("/Media/Anime"));
        assert!(!set.has_ancestor_or_self("/Media/Anime"));

        // Empty and whitespace inserts are ignored in standard slash-rooted mode.
        set.insert("");
        set.insert("   ");
        assert!(set.is_empty());

        set.insert("/Media/");
        set.insert(r"\\Nas\Share\Anime\");
        assert!(!set.is_empty());

        assert!(set.has_strict_ancestor("/Media/Anime/Ep1.strm"));
        assert!(set.has_strict_ancestor(r"\Media\Anime\Ep1.strm"));
        assert!(!set.has_strict_ancestor("/Media"));
        assert!(!set.has_strict_ancestor("/Media/"));
        assert!(set.has_ancestor_or_self("/Media"));
        assert!(set.has_ancestor_or_self("/Media/"));
        assert!(set.has_ancestor_or_self("/Media/Anime/Ep1.strm"));

        // Sibling prefix must not collide.
        assert!(!set.has_strict_ancestor("/Media2/Anime"));
        assert!(!set.has_ancestor_or_self("/Media2/Anime"));

        // UNC prefix handling.
        assert!(set.has_strict_ancestor("//Nas/Share/Anime/S01/E01.strm"));
        assert!(!set.has_strict_ancestor("//Nas/Share/Anime"));
        assert!(set.has_ancestor_or_self("//Nas/Share/Anime"));
        assert!(!set.has_strict_ancestor("//Nas/Share/Anime2/S01"));

        // Root "/" covers all rooted descendants, not "/" itself or relative paths.
        let mut root_set = AncestorPrefixSet::new();
        root_set.insert("/");
        assert!(!root_set.is_empty());
        assert!(!root_set.has_strict_ancestor("/"));
        assert!(root_set.has_ancestor_or_self("/"));
        assert!(root_set.has_strict_ancestor("/Media"));
        assert!(root_set.has_strict_ancestor("//Nas/Share"));
        assert!(!root_set.has_strict_ancestor("Media/Anime"));
        assert!(!root_set.has_strict_ancestor(""));
        assert!(!root_set.has_ancestor_or_self(""));
    }

    #[test]
    fn test_classify_slash_path_root_and_absolute_path_str() {
        assert_eq!(
            classify_slash_path_root("/"),
            SlashPathRoot::Posix { rest: "" }
        );
        assert_eq!(
            classify_slash_path_root("/Media/Movies"),
            SlashPathRoot::Posix {
                rest: "Media/Movies"
            }
        );
        assert_eq!(
            classify_slash_path_root("//Media"),
            SlashPathRoot::Posix { rest: "Media" }
        );
        assert_eq!(
            classify_slash_path_root("///server/share"),
            SlashPathRoot::Posix {
                rest: "server/share"
            }
        );
        assert_eq!(
            classify_slash_path_root("C:/"),
            SlashPathRoot::WindowsDrive {
                drive: "C:",
                rest: ""
            }
        );
        assert_eq!(
            classify_slash_path_root("C:///Media/Anime"),
            SlashPathRoot::WindowsDrive {
                drive: "C:",
                rest: "Media/Anime"
            }
        );
        assert_eq!(
            classify_slash_path_root("C:"),
            SlashPathRoot::WindowsDriveRelative {
                drive: "C:",
                rest: ""
            }
        );
        assert_eq!(
            classify_slash_path_root("C:foo/bar"),
            SlashPathRoot::WindowsDriveRelative {
                drive: "C:",
                rest: "foo/bar"
            }
        );
        assert_eq!(
            classify_slash_path_root("//server/share"),
            SlashPathRoot::Unc {
                root: "//server/share",
                server: "server",
                share: "share",
                rest: ""
            }
        );
        assert_eq!(
            classify_slash_path_root("//server/share/Movies/Anime"),
            SlashPathRoot::Unc {
                root: "//server/share",
                server: "server",
                share: "share",
                rest: "Movies/Anime"
            }
        );
        assert_eq!(
            classify_slash_path_root("Re:Zero"),
            SlashPathRoot::Relative { rest: "Re:Zero" }
        );

        assert!(is_absolute_path_str("/strm"));
        assert!(is_absolute_path_str("C:/strm"));
        assert!(is_absolute_path_str(r"C:\strm"));
        assert!(is_absolute_path_str(r"\\server\share\strm"));
        assert!(is_absolute_path_str(r"\\?\C:\strm"));
        assert!(is_absolute_path_str(r"\\.\C:\strm"));
        assert!(!is_absolute_path_str("Re:Zero"));
        assert!(!is_absolute_path_str("Season 1: Special"));
        assert!(!is_absolute_path_str("C:foo"));
        assert!(!is_absolute_path_str(""));
    }

    #[test]
    fn test_posix_parent_dir_cross_platform_rules() {
        assert_eq!(posix_parent_dir(""), "/");
        assert_eq!(posix_parent_dir("/"), "/");
        assert_eq!(posix_parent_dir("///"), "/");
        assert_eq!(posix_parent_dir("/Media"), "/");
        assert_eq!(posix_parent_dir("/Media/"), "/");
        assert_eq!(posix_parent_dir("/Media/Anime/ep1.mkv"), "/Media/Anime");
        assert_eq!(posix_parent_dir(r"\Media\Anime\ep1.mkv"), "/Media/Anime");
        assert_eq!(posix_parent_dir("Re:Zero/S01/ep1.mkv"), "Re:Zero/S01");
        assert_eq!(posix_parent_dir("Re:Zero"), "");
        assert_eq!(posix_parent_dir("C:foo"), "");
        assert_eq!(posix_parent_dir("C:foo/bar"), "C:foo");
        assert_eq!(posix_parent_dir("/a//b//"), "/a");
        assert_eq!(posix_parent_dir("/a/."), "/");
        assert_eq!(posix_parent_dir("a/b/."), "a");
    }

    #[test]
    fn test_windows_drive_root_preservation_and_ancestor_set() {
        assert_eq!(norm_slash_path(r"C:\"), "C:/");
        assert_eq!(norm_slash_path("C:/"), "C:/");
        assert_eq!(norm_slash_path(r"C:\\\"), "C:/");
        assert_eq!(norm_slash_path("C:"), "C:");
        assert!(matches!(norm_slash_path_cow("C:/"), Cow::Borrowed("C:/")));
        assert!(matches!(norm_slash_path_cow("C:///"), Cow::Borrowed("C:/")));

        assert_eq!(parent_slash_path(r"C:\"), "C:/");
        assert_eq!(parent_slash_path("C:/"), "C:/");
        assert_eq!(parent_slash_path("C:/Media"), "C:/");
        assert_eq!(parent_slash_path(r"C:\Media\Anime\"), "C:/Media");
        assert_eq!(parent_slash_path("//server/share"), "//server/share");
        assert_eq!(parent_slash_path("//server/share/Movies"), "//server/share");
        assert_eq!(
            parent_slash_path("//server/share/Movies/Anime"),
            "//server/share/Movies"
        );

        assert!(is_strict_descendant_path("C:/Media", "C:/"));
        assert!(is_strict_descendant_path(r"C:\Media\Anime", r"C:\"));
        assert!(!is_strict_descendant_path("C:/", "C:/"));
        assert!(!is_strict_descendant_path("D:/Media", "C:/"));
        assert!(!is_strict_descendant_path("C:Media", "C:/"));
        assert!(!is_strict_descendant_path("C:/Media", "C:"));

        let mut drive_set = AncestorPrefixSet::new();
        drive_set.insert(r"C:\");
        assert!(!drive_set.has_strict_ancestor("C:/"));
        assert!(drive_set.has_ancestor_or_self("C:/"));
        assert!(drive_set.has_ancestor_or_self(r"C:\"));
        assert!(drive_set.has_strict_ancestor("C:/Media"));
        assert!(drive_set.has_strict_ancestor(r"C:\Media\Anime\Ep1.strm"));
        assert!(!drive_set.has_strict_ancestor("C:Media"));
        assert!(!drive_set.has_strict_ancestor("D:/Media"));

        let mut drive_rel_set = AncestorPrefixSet::new();
        drive_rel_set.insert("C:");
        assert!(!drive_rel_set.has_strict_ancestor("C:/Media"));
    }

    #[test]
    fn test_ancestor_prefix_set_relative_root_edge_cases() {
        let mut set = AncestorPrefixSet::new_relative_root();
        assert!(set.is_empty());

        set.insert("Anime/Show");
        assert!(!set.has_strict_ancestor("Anime/Show"));
        assert!(set.has_ancestor_or_self("Anime/Show"));
        assert!(set.has_strict_ancestor("Anime/Show/Season 1"));
        assert!(set.has_ancestor_or_self("Anime/Show/Season 1"));
        assert!(!set.has_strict_ancestor("Anime/Show2/Season 1"));
        assert!(!set.has_ancestor_or_self("Anime/Show2/Season 1"));
        assert!(!set.has_strict_ancestor(""));
        assert!(!set.has_ancestor_or_self(""));

        let mut root_set = AncestorPrefixSet::new_relative_root();
        root_set.insert("");
        assert!(!root_set.is_empty());
        assert!(!root_set.has_strict_ancestor(""));
        assert!(root_set.has_ancestor_or_self(""));
        assert!(root_set.has_strict_ancestor("Anime"));
        assert!(root_set.has_strict_ancestor("Anime/Show"));
        assert!(root_set.has_ancestor_or_self("Anime/Show"));

        // Google Drive folder names with leading/trailing spaces must preserve whitespace.
        let mut trailing_space = AncestorPrefixSet::new_relative_root();
        trailing_space.insert("Anime/Show ");
        assert!(!trailing_space.has_strict_ancestor("Anime/Show/Season 1"));
        assert!(!trailing_space.has_ancestor_or_self("Anime/Show"));
        assert!(trailing_space.has_ancestor_or_self("Anime/Show "));
        assert!(trailing_space.has_strict_ancestor("Anime/Show /Season 1"));
        assert!(trailing_space.has_strict_ancestor(r"\Anime\Show \Season 1"));

        let mut space_segment = AncestorPrefixSet::new_relative_root();
        space_segment.insert("Anime/ ");
        assert!(!space_segment.has_strict_ancestor("Anime/Show"));
        assert!(!space_segment.has_ancestor_or_self("Anime"));
        assert!(space_segment.has_ancestor_or_self("Anime/ "));
        assert!(space_segment.has_strict_ancestor("Anime/ /Season 1"));

        let mut root_like_space = AncestorPrefixSet::new_relative_root();
        root_like_space.insert(" / ");
        assert!(!root_like_space.has_strict_ancestor("Anime/Show"));
        assert!(!root_like_space.has_ancestor_or_self(""));
        assert!(root_like_space.has_ancestor_or_self(" / "));
        assert!(root_like_space.has_strict_ancestor(" / /Child"));
        assert!(root_like_space.has_strict_ancestor(r" \ \Child"));
    }

    #[test]
    fn test_join_rel_path_valid_and_rejects_traversal() {
        let tmp = tempfile::TempDir::new().unwrap();
        let base = tmp.path();

        let ok = join_rel_path(base, "Anime/Season 1/poster.jpg").unwrap();
        assert_eq!(ok, base.join("Anime").join("Season 1").join("poster.jpg"));

        for bad in [
            "",
            "/",
            "../escape",
            "a/../../escape",
            "./local",
            "bad\0name",
        ] {
            assert!(
                join_rel_path(base, bad).is_err(),
                "expected join_rel_path to reject {:?}",
                bad
            );
        }
    }

    #[test]
    fn test_strip_windows_verbatim_prefix_and_canonicalize_clean() {
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\?\C:\Media\strm"),
            r"C:\Media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str("//?/C:/Media/strm"),
            "C:/Media/strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\.\C:\Media\strm"),
            r"C:\Media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str("//./C:/Media/strm"),
            "C:/Media/strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\?\UNC\nas\media\strm"),
            r"\\nas\media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str("//?/UNC/nas/media/strm"),
            "//nas/media/strm"
        );

        let tmp = tempfile::TempDir::new().unwrap();
        let canon = canonicalize_clean(tmp.path()).unwrap();
        let canon_str = canon.to_string_lossy();
        assert!(!canon_str.starts_with(r"\\?\"));
        assert!(!canon_str.starts_with("//?/"));
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(&format!(r"\\?\{}", canon_str))),
            canon
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(&format!("//?/{}", canon_str))),
            canon
        );
    }

    #[test]
    fn test_path_comparison_helpers_verbatim_and_case_behavior() {
        // Verbatim prefixes are stripped before component comparison on all platforms.
        assert!(path_eq(
            Path::new(r"\\?\C:\Media\strm"),
            Path::new(r"C:\Media\strm")
        ));
        assert!(path_eq(
            Path::new("//?/C:/Media/strm"),
            Path::new("C:/Media/strm")
        ));
        assert!(path_eq(
            Path::new(r"\\?\UNC\nas\media\strm"),
            Path::new(r"\\nas\media\strm")
        ));
        assert!(path_eq_or_starts_with(
            Path::new(r"\\?\/media/strm/show.mkv"),
            Path::new("/media/strm")
        ));
        assert!(path_strictly_within(
            Path::new(r"\\?\/media/strm/show.mkv"),
            Path::new("/media/strm")
        ));
        assert!(!path_strictly_within(
            Path::new(r"\\?\/media/strm"),
            Path::new("/media/strm")
        ));

        // Empty prefix/ancestor edge cases.
        assert!(path_eq_or_starts_with(Path::new(""), Path::new("")));
        assert!(!path_eq_or_starts_with(Path::new("/media"), Path::new("")));
        assert!(!path_strictly_within(Path::new(""), Path::new("")));
        assert!(!path_strictly_within(Path::new("/media"), Path::new("")));

        // Sibling prefix must never match.
        assert!(!path_eq_or_starts_with(
            Path::new("/media2/show"),
            Path::new("/media")
        ));
        assert!(!path_strictly_within(
            Path::new("/media2/show"),
            Path::new("/media")
        ));
        assert!(path_strictly_within(
            Path::new("/media/show"),
            Path::new("/")
        ));
        assert!(!path_strictly_within(Path::new("/"), Path::new("/")));

        // Case-insensitive helpers handle differing casing, verbatim prefixes, and trailing dots/spaces.
        assert!(path_eq_or_starts_with_case_insensitive(
            Path::new(r"\\?\/app/data/strmflow.db"),
            Path::new("/App/Data"),
            true
        ));
        assert!(path_eq_case_insensitive(
            Path::new(r"\\?\/app/data"),
            Path::new("/App/Data"),
            false
        ));
        assert!(!path_eq_case_insensitive(
            Path::new("/app/data/strmflow.db"),
            Path::new("/App/Data"),
            false
        ));
        assert!(path_strictly_within_case_insensitive(
            Path::new("/app/data/strmflow.db"),
            Path::new("/App/Data"),
            true
        ));
        assert!(!path_strictly_within_case_insensitive(
            Path::new("/app/data"),
            Path::new("/App/Data"),
            true
        ));
        assert!(path_strictly_within_case_insensitive(
            Path::new("/app/data. /strmflow.db"),
            Path::new("/App/Data"),
            true
        ));
        assert!(!path_strictly_within_case_insensitive(
            Path::new("/app/data. /strmflow.db"),
            Path::new("/App/Data"),
            false
        ));

        // Platform-specific case sensitivity.
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            assert!(!path_eq(Path::new("/App/Data"), Path::new("/app/data")));
            assert!(!path_eq_or_starts_with(
                Path::new("/app/data/strmflow.db"),
                Path::new("/App/Data")
            ));
            assert!(!path_strictly_within(
                Path::new("/app/data/strmflow.db"),
                Path::new("/App/Data")
            ));
        }

        #[cfg(any(windows, target_os = "macos"))]
        {
            assert!(path_eq(Path::new("/App/Data"), Path::new("/app/data")));
            assert!(path_eq_or_starts_with(
                Path::new("/app/data/strmflow.db"),
                Path::new("/App/Data")
            ));
            assert!(path_strictly_within(
                Path::new("/app/data/strmflow.db"),
                Path::new("/App/Data")
            ));
        }

        #[cfg(windows)]
        {
            assert!(path_eq(
                Path::new(r"\\?\C:\App\data"),
                Path::new(r"c:\app\data")
            ));
            assert!(path_strictly_within(
                Path::new(r"c:\app\data\strmflow.db"),
                Path::new(r"C:\App\data")
            ));
            assert!(path_strictly_within(
                Path::new(r"\\?\C:\Media\strm\NewShow"),
                Path::new(r"c:\media\strm")
            ));
        }
    }

    #[test]
    fn test_non_empty_parent_and_unique_sibling_tmp_path_for_bare_relative_path() {
        let bare = Path::new("foo.strm");
        assert_eq!(non_empty_parent(bare), None);
        let tmp = unique_sibling_tmp_path(bare);
        assert_eq!(tmp.parent(), Some(Path::new(".")));
        let name = tmp.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with(ATOMIC_TMP_FILE_PREFIX));
        assert!(name.ends_with(ATOMIC_TMP_FILE_SUFFIX));
        assert_eq!(name.len(), 19, "compact temp filename must be 19 chars");
    }

    #[test]
    fn test_format_windows_io_path_str_drive_unc_mixed_and_verbatim() {
        // Short drive and UNC paths below 240 UTF-16 code units stay unchanged.
        let short_drive = r"C:\Media\Anime\Episode 01.strm";
        assert!(matches!(
            format_windows_io_path_str(short_drive),
            Cow::Borrowed(s) if s == short_drive
        ));
        let short_unc = r"\\nas\media\Anime\Episode 01.strm";
        assert!(matches!(
            format_windows_io_path_str(short_unc),
            Cow::Borrowed(s) if s == short_unc
        ));

        // Drive path at or above 240 UTF-16 code units gets normalized and prefixed with `\\?\`.
        let deep_seg = "a".repeat(60);
        let long_drive = format!(
            "D:/Media/{}/{}/{}/{}/Episode.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        );
        assert!(long_drive.encode_utf16().count() >= WINDOWS_LONG_PATH_THRESHOLD_UTF16);
        assert_eq!(
            format_windows_io_path_str(&long_drive),
            format!(
                r"\\?\D:\Media\{}\{}\{}\{}\Episode.strm",
                deep_seg, deep_seg, deep_seg, deep_seg
            )
        );

        // Mixed slashes and `.` / `..` segments are normalized before prepending `\\?\`.
        let mixed_long = format!(
            r"D:\Media/{}/./skip\../{}/{}/{}/Ep.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        );
        assert_eq!(
            format_windows_io_path_str(&mixed_long),
            format!(
                r"\\?\D:\Media\{}\{}\{}\{}\Ep.strm",
                deep_seg, deep_seg, deep_seg, deep_seg
            )
        );

        // UNC path at or above 240 UTF-16 code units converts to `\\?\UNC\server\share\...`.
        let long_unc = format!(
            r"\\nas-host\media-share\{}/{}/{}/{}/Show.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        );
        assert!(long_unc.encode_utf16().count() >= WINDOWS_LONG_PATH_THRESHOLD_UTF16);
        assert_eq!(
            format_windows_io_path_str(&long_unc),
            format!(
                r"\\?\UNC\nas-host\media-share\{}\{}\{}\{}\Show.strm",
                deep_seg, deep_seg, deep_seg, deep_seg
            )
        );

        let slash_unc = format!(
            "//nas-host/media-share/{}/{}/{}/{}/Show.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        );
        assert_eq!(
            format_windows_io_path_str(&slash_unc),
            format!(
                r"\\?\UNC\nas-host\media-share\{}\{}\{}\{}\Show.strm",
                deep_seg, deep_seg, deep_seg, deep_seg
            )
        );

        // Already-verbatim paths preserve their verbatim root and normalize mixed slashes.
        let verbatim_clean = r"\\?\C:\Short\Path.strm";
        assert!(matches!(
            format_windows_io_path_str(verbatim_clean),
            Cow::Borrowed(s) if s == verbatim_clean
        ));
        assert_eq!(
            format_windows_io_path_str("//?/C:/Short/Sub/../Path.strm"),
            r"\\?\C:\Short\Path.strm"
        );
        assert_eq!(
            format_windows_io_path_str("//?/unc/nas/share/dir/file.strm"),
            r"\\?\UNC\nas\share\dir\file.strm"
        );

        // Win32 device paths and Unix paths are left untouched.
        assert!(matches!(
            format_windows_io_path_str(r"\\.\pipe\strmflow"),
            Cow::Borrowed(r"\\.\pipe\strmflow")
        ));
        let unix_long = format!(
            "/media/{}/{}/{}/{}/ep.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        );
        assert!(matches!(
            format_windows_io_path_str(&unix_long),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn test_to_windows_io_path_platform_behavior_and_compact_token() {
        let token = compact_temp_token();
        assert_eq!(token.len(), 10);
        assert!(token
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

        let deep_seg = "s".repeat(65);
        let long_drive = PathBuf::from(format!(
            r"C:\Media\{}\{}\{}\{}\Ep.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        ));
        #[cfg(not(windows))]
        assert!(matches!(to_windows_io_path(&long_drive), Cow::Borrowed(_)));
        #[cfg(windows)]
        assert!(to_windows_io_path(&long_drive)
            .to_string_lossy()
            .starts_with(r"\\?\C:\"));
    }

    #[cfg(windows)]
    #[test]
    fn test_windows_long_path_atomic_write_copy_and_canonicalize() {
        let dir = tempfile::tempdir().unwrap();
        let mut deep = dir.path().to_path_buf();
        for i in 0..6 {
            deep.push(format!("segment_{}_{}", i, "x".repeat(42)));
        }
        let target = deep.join("episode_long_path_test.nfo");
        assert!(
            target.to_string_lossy().encode_utf16().count() > 260,
            "target path must exceed MAX_PATH: {}",
            target.display()
        );

        atomic_write_file(&target, b"<nfo>long-path</nfo>").unwrap();
        assert_eq!(
            std::fs::read(to_windows_io_path(&target)).unwrap(),
            b"<nfo>long-path</nfo>"
        );

        let canon = canonicalize_clean(&target).unwrap();
        assert!(!canon.to_string_lossy().starts_with(r"\\?\"));

        let copied = deep.join("episode_long_path_copy.nfo");
        atomic_copy_file(&target, &copied, None).unwrap();
        assert_eq!(
            std::fs::read(to_windows_io_path(&copied)).unwrap(),
            b"<nfo>long-path</nfo>"
        );
    }

    #[test]
    fn test_atomic_write_file_synced_writes_and_replaces_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("nested").join("journal.json");

        atomic_write_file_synced(&target, b"{\"v\":1}").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"{\"v\":1}");

        atomic_write_file_synced(&target, b"{\"v\":2}").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"{\"v\":2}");

        let leftovers: Vec<_> = std::fs::read_dir(target.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(ATOMIC_TMP_FILE_PREFIX)
            })
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn test_path_lookup_key_for_mode_rules() {
        // Case-insensitive modes fold folder and filename case; Unix mode stays case-sensitive.
        let upper = Path::new("/Media/Anime/Season 1/Episode 01.STRM");
        let lower = Path::new("/media/anime/season 1/episode 01.strm");
        assert_eq!(
            path_lookup_key_for_mode(upper, PathLookupMode::WindowsCaseInsensitive),
            path_lookup_key_for_mode(lower, PathLookupMode::WindowsCaseInsensitive)
        );
        assert_eq!(
            path_lookup_key_for_mode(upper, PathLookupMode::CaseInsensitive),
            path_lookup_key_for_mode(lower, PathLookupMode::CaseInsensitive)
        );
        assert_ne!(
            path_lookup_key_for_mode(upper, PathLookupMode::CaseSensitive),
            path_lookup_key_for_mode(lower, PathLookupMode::CaseSensitive)
        );

        // Windows verbatim and UNC prefixes are normalized away across all modes.
        assert_eq!(
            path_lookup_key_for_mode(
                Path::new(r"\\?\C:\Media\Show\Ep1.strm"),
                PathLookupMode::WindowsCaseInsensitive
            ),
            path_lookup_key_for_mode(
                Path::new("c:/media/show/ep1.strm"),
                PathLookupMode::WindowsCaseInsensitive
            )
        );
        assert_eq!(
            path_lookup_key_for_mode(
                Path::new(r"\\?\UNC\NAS\Media\Show\Ep1.strm"),
                PathLookupMode::WindowsCaseInsensitive
            ),
            path_lookup_key_for_mode(
                Path::new("//nas/media/show/ep1.strm"),
                PathLookupMode::WindowsCaseInsensitive
            )
        );
        assert_eq!(
            path_lookup_key_for_mode(
                Path::new(r"\\?\/media/Show/Ep1.strm"),
                PathLookupMode::CaseSensitive
            ),
            path_lookup_key_for_mode(
                Path::new("/media/Show/Ep1.strm"),
                PathLookupMode::CaseSensitive
            )
        );

        // Trailing dots and spaces on path segments are trimmed only in Windows mode.
        let trailing = Path::new("/Media/Show. /Ep1.strm ");
        let clean = Path::new("/media/show/ep1.strm");
        assert_eq!(
            path_lookup_key_for_mode(trailing, PathLookupMode::WindowsCaseInsensitive),
            path_lookup_key_for_mode(clean, PathLookupMode::WindowsCaseInsensitive)
        );
        assert_ne!(
            path_lookup_key_for_mode(trailing, PathLookupMode::CaseInsensitive),
            path_lookup_key_for_mode(clean, PathLookupMode::CaseInsensitive)
        );
        assert_ne!(
            path_lookup_key_for_mode(trailing, PathLookupMode::CaseSensitive),
            path_lookup_key_for_mode(clean, PathLookupMode::CaseSensitive)
        );
    }

    #[test]
    fn test_path_lookup_set_membership_and_platform_default() {
        let mut win_set = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
        assert!(win_set.is_empty());
        assert!(win_set.insert(r"\\?\C:\Library\Movies. \Inception.strm"));
        assert!(!win_set.insert("c:/library/movies/inception.strm"));
        assert_eq!(win_set.len(), 1);
        assert!(win_set.contains(r"C:\LIBRARY\MOVIES\INCEPTION.STRM"));
        assert!(win_set.contains("c:/library/movies. /inception.strm "));
        assert!(!win_set.contains("c:/library/movies/interstellar.strm"));

        let mut win_extra = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
        win_extra.insert("C:/Library/TV/Pilot.strm");
        win_set.extend_from(win_extra);
        assert_eq!(win_set.len(), 2);
        assert!(win_set.contains(r"c:\library\tv\pilot.strm"));

        let mut mac_set = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
        assert!(mac_set.insert("/Volumes/Media/Show/Ep1.strm"));
        assert!(mac_set.contains("/volumes/media/show/ep1.strm"));
        assert!(!mac_set.contains("/volumes/media/show. /ep1.strm"));

        let mut unix_set = PathLookupSet::with_mode(PathLookupMode::CaseSensitive);
        assert!(unix_set.insert("/srv/Media/Show/Ep1.strm"));
        assert!(unix_set.contains("/srv/Media/Show/Ep1.strm"));
        assert!(!unix_set.contains("/srv/media/show/ep1.strm"));

        let default_key_a = path_lookup_key(Path::new("/App/Data/Show.strm"));
        let default_key_b = path_lookup_key(Path::new("/app/data/show.strm"));
        #[cfg(any(windows, target_os = "macos"))]
        assert_eq!(default_key_a, default_key_b);
        #[cfg(not(any(windows, target_os = "macos")))]
        assert_ne!(default_key_a, default_key_b);
    }

    #[test]
    fn test_sanitize_windows_local_segment_ntfs_chars_trailing_and_dos_names() {
        assert_eq!(
            sanitize_windows_local_segment(r#"A:B*C?D"E<F>G|H"#),
            "A\u{FF1A}B\u{FF0A}C\u{FF1F}D\u{FF02}E\u{FF1C}F\u{FF1E}G\u{FF5C}H"
        );
        assert_eq!(
            sanitize_windows_local_segment("A: Movie"),
            "A\u{FF1A} Movie"
        );
        assert_eq!(
            sanitize_windows_local_segment("Mission: Impossible"),
            "Mission\u{FF1A} Impossible"
        );
        assert_eq!(sanitize_windows_local_segment("Who?"), "Who\u{FF1F}");
        assert_eq!(sanitize_windows_local_segment("Mr."), "Mr\u{FF0E}");
        assert_eq!(
            sanitize_windows_local_segment("Mr..."),
            "Mr\u{FF0E}\u{FF0E}\u{FF0E}"
        );
        assert_eq!(sanitize_windows_local_segment("Title "), "Title\u{2420}");
        assert_eq!(
            sanitize_windows_local_segment("Title. "),
            "Title\u{FF0E}\u{2420}"
        );
        assert_eq!(
            sanitize_windows_local_segment("Title ."),
            "Title\u{2420}\u{FF0E}"
        );

        let reserved_bases = [
            "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
            "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
        ];
        for base in reserved_bases {
            assert!(is_windows_reserved_device_name(base));
            assert_eq!(sanitize_windows_local_segment(base), format!("_{}", base));

            let lower_ext = format!("{}.mkv", base.to_ascii_lowercase());
            assert!(is_windows_reserved_device_name(&lower_ext));
            assert_eq!(
                sanitize_windows_local_segment(&lower_ext),
                format!("_{}", lower_ext)
            );
        }
        assert_eq!(sanitize_windows_local_segment("NUL.txt"), "_NUL.txt");
        assert_eq!(sanitize_windows_local_segment("lpt1.mkv"), "_lpt1.mkv");
        assert_eq!(sanitize_windows_local_segment("CON .mkv"), "_CON .mkv");
        assert_eq!(sanitize_windows_local_segment("COM0"), "COM0");
        assert_eq!(sanitize_windows_local_segment("COM10"), "COM10");
        assert_eq!(sanitize_windows_local_segment("CONSOLE"), "CONSOLE");

        // Idempotency: sanitizing an already-sanitized segment yields the exact same output.
        for sample in [
            "A: Movie",
            "Mission: Impossible?",
            "Mr.",
            "Title ",
            "CON",
            "NUL.txt",
            "lpt1.mkv",
        ] {
            let once = sanitize_windows_local_segment(sample);
            let twice = sanitize_windows_local_segment(&once);
            assert_eq!(once, twice, "must be idempotent for '{}'", sample);
            assert!(
                segment_needs_windows_sanitize_fallback(&once),
                "fallback detector must flag '{}'",
                once
            );
        }
        assert!(!segment_needs_windows_sanitize_fallback("NormalFolder"));
        assert!(!segment_needs_windows_sanitize_fallback("_NormalFolder"));

        // Platform-dispatched helper leaves Unix/macOS segments unchanged.
        #[cfg(not(windows))]
        {
            assert_eq!(sanitize_local_segment("A: Movie"), "A: Movie");
            assert_eq!(sanitize_local_segment("CON.mkv"), "CON.mkv");
        }
        #[cfg(windows)]
        {
            assert_eq!(sanitize_local_segment("A: Movie"), "A\u{FF1A} Movie");
            assert_eq!(sanitize_local_segment("CON.mkv"), "_CON.mkv");
        }
    }

    #[cfg(unix)]
    #[test]
    fn test_create_dir_all_and_atomic_io_inherit_ancestor_unix_permissions() {
        use std::os::unix::fs::{lchown, MetadataExt, PermissionsExt};

        let tmp = tempfile::tempdir().unwrap();
        let library_777 = tmp.path().join("Anime777");
        std::fs::create_dir(&library_777).unwrap();
        std::fs::set_permissions(&library_777, std::fs::Permissions::from_mode(0o777)).unwrap();

        let nested_season = library_777.join("ShowA").join("Season 4");
        create_dir_all_inheriting_perms(&nested_season).unwrap();
        assert_eq!(
            std::fs::metadata(library_777.join("ShowA"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o777
        );
        assert_eq!(
            std::fs::metadata(&nested_season)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o777
        );

        let strm = nested_season.join("Ep01.strm");
        atomic_write_file(&strm, b"/Y/Anime/ShowA/Season 4/Ep01.mkv").unwrap();
        assert_eq!(
            std::fs::metadata(&strm).unwrap().permissions().mode() & 0o777,
            0o666
        );

        let copied = nested_season.join("Ep01.nfo");
        atomic_copy_file(&strm, &copied, None).unwrap();
        assert_eq!(
            std::fs::metadata(&copied).unwrap().permissions().mode() & 0o777,
            0o666
        );

        let no_clobber = nested_season.join("Ep01-thumb.jpg");
        atomic_copy_file_no_clobber(&strm, &no_clobber).unwrap();
        assert_eq!(
            std::fs::metadata(&no_clobber).unwrap().permissions().mode() & 0o777,
            0o666
        );

        let library_2775 = tmp.path().join("Movies2775");
        std::fs::create_dir(&library_2775).unwrap();
        std::fs::set_permissions(&library_2775, std::fs::Permissions::from_mode(0o2775)).unwrap();

        let movie_dir = library_2775.join("Dune (2021)");
        create_dir_all_inheriting_perms(&movie_dir).unwrap();
        let movie_mode = std::fs::metadata(&movie_dir).unwrap().permissions().mode();
        assert_eq!(movie_mode & 0o777, 0o775);
        assert_eq!(movie_mode & 0o2000, 0o2000);

        let movie_strm = movie_dir.join("Dune.strm");
        atomic_write_file(&movie_strm, b"/Y/Movies/Dune.mkv").unwrap();
        assert_eq!(
            std::fs::metadata(&movie_strm).unwrap().permissions().mode() & 0o777,
            0o664
        );

        // When running as root (e.g. Docker PUID=0), newly created dirs and files also inherit
        // a non-root ancestor's uid:gid so media servers like Emby keep full write access.
        if std::fs::metadata(&library_777).unwrap().uid() == 0 {
            let emby_root = tmp.path().join("EmbyOwned");
            std::fs::create_dir(&emby_root).unwrap();
            lchown(&emby_root, Some(999), Some(996)).unwrap();
            std::fs::set_permissions(&emby_root, std::fs::Permissions::from_mode(0o755)).unwrap();

            let child_file = emby_root
                .join("NewShow")
                .join("Season 1")
                .join("S01E01.strm");
            atomic_write_file(&child_file, b"/Y/NewShow/S01E01.mkv").unwrap();

            let show_meta = std::fs::metadata(emby_root.join("NewShow")).unwrap();
            assert_eq!((show_meta.uid(), show_meta.gid()), (999, 996));
            let season_meta = std::fs::metadata(child_file.parent().unwrap()).unwrap();
            assert_eq!((season_meta.uid(), season_meta.gid()), (999, 996));
            let file_meta = std::fs::metadata(&child_file).unwrap();
            assert_eq!((file_meta.uid(), file_meta.gid()), (999, 996));
        }
    }
}
