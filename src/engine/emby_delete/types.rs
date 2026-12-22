use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, SyncTask, DEFAULT_MAX_DELETE_COUNT, DEFAULT_MAX_DELETE_RATIO};
use std::path::PathBuf;

pub(in crate::engine) const EMBY_DEFAULT_ROOT_TASK_ID: &str = "__emby_default_strm_root__";
const EMBY_DEFAULT_ROOT_TASK_NAME: &str = "默认 STRM 根目录";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmbyDeleteOutcome {
    Deleted(PathBuf),
    CircuitBreakerTriggered {
        path: PathBuf,
        batch_id: String,
    },
    NotFound,
    Rejected,
    SemaphoreClosed,
    TimedOut {
        stage: &'static str,
    },
    ShuttingDown,
    IoError {
        operation: &'static str,
        message: String,
    },
}

pub(super) struct MatchedEmbyTarget {
    pub(super) raw_root: PathBuf,
    pub(super) canonical_root: PathBuf,
    pub(super) canonical_strm: PathBuf,
    pub(super) task: Option<SyncTask>,
}

pub(super) enum EmbyTargetResolution {
    Matched(Box<MatchedEmbyTarget>),
    NotFound,
    Rejected,
    IoError {
        operation: &'static str,
        message: String,
    },
}

pub(in crate::engine) enum BoundedWait<T> {
    Ready(T),
    Outcome(EmbyDeleteOutcome),
}

pub(in crate::engine) struct EmbyBreakerScope {
    pub(in crate::engine) task_id: String,
    pub(in crate::engine) task_name: String,
    pub(in crate::engine) circuit_breaker_enabled: bool,
    pub(in crate::engine) max_delete_count: usize,
    pub(in crate::engine) max_delete_ratio: f64,
    pub(in crate::engine) strm_roots: Vec<PathBuf>,
}

impl EmbyBreakerScope {
    pub(super) fn from_match(matched: &MatchedEmbyTarget, cfg: &AppConfig) -> Self {
        match matched.task {
            Some(ref task) => Self {
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                circuit_breaker_enabled: task.circuit_breaker_enabled,
                max_delete_count: task.max_delete_count,
                max_delete_ratio: task.max_delete_ratio,
                strm_roots: SyncCoordinator::collect_task_strm_roots(task),
            },
            None => Self {
                task_id: EMBY_DEFAULT_ROOT_TASK_ID.to_string(),
                task_name: EMBY_DEFAULT_ROOT_TASK_NAME.to_string(),
                circuit_breaker_enabled: cfg.strm_defaults.default_circuit_breaker_enabled,
                max_delete_count: DEFAULT_MAX_DELETE_COUNT,
                max_delete_ratio: DEFAULT_MAX_DELETE_RATIO,
                strm_roots: vec![matched.canonical_root.clone()],
            },
        }
    }
}
