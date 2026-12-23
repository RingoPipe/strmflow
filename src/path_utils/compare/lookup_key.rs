use super::super::windows_io::strip_windows_verbatim_prefix;
use std::ffi::OsString;
#[cfg(not(windows))]
use std::path::PathBuf;
use std::path::{Component, Path};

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
