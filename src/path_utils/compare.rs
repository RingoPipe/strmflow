use super::windows_io::strip_windows_verbatim_prefix;
use std::collections::HashSet;
use std::ffi::OsString;
#[cfg(not(windows))]
use std::path::PathBuf;
use std::path::{Component, Path};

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
pub(super) fn path_eq_case_insensitive(
    a: &Path,
    b: &Path,
    strip_trailing_dots_spaces: bool,
) -> bool {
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
pub(super) fn path_strictly_within_case_insensitive(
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
