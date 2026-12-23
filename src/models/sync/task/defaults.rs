pub const DEFAULT_MAX_DELETE_COUNT: usize = 200;
pub const DEFAULT_MAX_DELETE_RATIO: f64 = 0.15;

pub(super) fn default_max_delete_count() -> usize {
    DEFAULT_MAX_DELETE_COUNT
}

pub(super) fn default_max_delete_ratio() -> f64 {
    DEFAULT_MAX_DELETE_RATIO
}

pub(super) fn default_threads() -> usize {
    0
}
