#[cfg(test)]
use std::collections::HashMap;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
#[cfg(test)]
use std::sync::OnceLock;

#[cfg(test)]
static COUNT_SURVIVING_CALLS_BY_DIR: OnceLock<parking_lot::Mutex<HashMap<PathBuf, usize>>> =
    OnceLock::new();

#[cfg(test)]
pub(super) fn record_count_surviving_call(dir: &Path) {
    let map = COUNT_SURVIVING_CALLS_BY_DIR.get_or_init(|| parking_lot::Mutex::new(HashMap::new()));
    *map.lock().entry(dir.to_path_buf()).or_insert(0) += 1;
}

#[cfg(test)]
pub(crate) fn test_count_surviving_calls_for_dir(dir: &Path) -> usize {
    COUNT_SURVIVING_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
        .lock()
        .get(dir)
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) fn test_reset_count_surviving_calls_for_dir(dir: &Path) {
    COUNT_SURVIVING_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
        .lock()
        .remove(dir);
}

#[cfg(test)]
static READ_DIR_CALLS_BY_DIR: OnceLock<parking_lot::Mutex<HashMap<PathBuf, usize>>> =
    OnceLock::new();

#[cfg(test)]
pub(crate) fn test_read_dir_calls_for_dir(dir: &Path) -> usize {
    READ_DIR_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
        .lock()
        .get(dir)
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) fn test_reset_read_dir_calls_for_dir(dir: &Path) {
    READ_DIR_CALLS_BY_DIR
        .get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
        .lock()
        .remove(dir);
}

pub(in crate::metadata) fn tracked_read_dir(dir: &Path) -> std::io::Result<std::fs::ReadDir> {
    #[cfg(test)]
    {
        let map = READ_DIR_CALLS_BY_DIR.get_or_init(|| parking_lot::Mutex::new(HashMap::new()));
        *map.lock().entry(dir.to_path_buf()).or_insert(0) += 1;
    }
    std::fs::read_dir(dir)
}
