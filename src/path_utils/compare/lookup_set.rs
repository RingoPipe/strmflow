use super::lookup_key::{path_lookup_key_for_mode, PathLookupKey, PathLookupMode};
use std::collections::HashSet;
use std::path::Path;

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
