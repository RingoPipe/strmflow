use super::super::super::MAX_SAMPLE_ACTIONS;
use super::super::state::FullSyncRunState;
use crate::job_control::JobControl;
use crate::models::PendingApprovalBatch;
use anyhow::{anyhow, Result};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) async fn delete_or_defer_local_only_metas(
    dry_run: bool,
    task_ctrl: &Arc<JobControl>,
    local_metas_to_delete: Vec<(PathBuf, String)>,
    pending_approval: &mut Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if local_metas_to_delete.is_empty() {
        return Ok(());
    }
    if state.was_cancelled || task_ctrl.is_cancelled() {
        state.was_cancelled = true;
        return Ok(());
    }
    if state.stats.circuit_breaker_triggered {
        if let Some((ref mut batch, _)) = pending_approval {
            batch.delete_meta_paths.extend(
                local_metas_to_delete
                    .into_iter()
                    .map(|(lp, _)| lp.to_string_lossy().to_string()),
            );
        }
        return Ok(());
    }

    let sample_room = MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len());
    let ctrl_bg = Arc::clone(task_ctrl);
    let (deleted_cnt, samples, errors, cancelled) = tokio::task::spawn_blocking(move || {
        delete_local_metas_blocking(&local_metas_to_delete, dry_run, sample_room, &ctrl_bg)
    })
    .await
    .map_err(|e| anyhow!("清理多余元数据任务异常: {}", e))?;
    if cancelled {
        state.was_cancelled = true;
    }
    state.stats.meta_deleted_or_gc += deleted_cnt;
    state.stats.sample_actions.extend(samples);
    state.stats.errors.extend(errors);
    Ok(())
}

fn delete_local_metas_blocking(
    local_metas_to_delete: &[(PathBuf, String)],
    dry_run: bool,
    sample_room: usize,
    ctrl: &JobControl,
) -> (usize, Vec<String>, Vec<String>, bool) {
    let mut cnt = 0usize;
    let mut samples = Vec::new();
    let mut errors = Vec::new();
    let mut cancelled = false;
    for (lp, rel_s) in local_metas_to_delete {
        if ctrl.is_cancelled() {
            cancelled = true;
            break;
        }
        if !dry_run {
            let io_lp = crate::path_utils::to_windows_io_path(lp);
            match std::fs::remove_file(io_lp.as_ref()) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    errors.push(format!("删除多余元数据失败 {}: {}", rel_s, e));
                    continue;
                }
            }
        }
        cnt += 1;
        if samples.len() < sample_room {
            samples.push(format!("[-多余元数据] {}", rel_s));
        }
    }
    (cnt, samples, errors, cancelled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_local_metas_blocking_handles_deleted_missing_and_error() {
        let tmp = tempfile::tempdir().unwrap();
        let ok_file = tmp.path().join("ok.nfo");
        let missing_file = tmp.path().join("missing.nfo");
        let blocked_dir = tmp.path().join("blocked.nfo");
        std::fs::write(&ok_file, b"<movie/>").unwrap();
        std::fs::create_dir(&blocked_dir).unwrap();

        let ctrl = JobControl::new();
        let items = vec![
            (ok_file.clone(), "ok.nfo".to_string()),
            (missing_file, "missing.nfo".to_string()),
            (blocked_dir.clone(), "blocked.nfo".to_string()),
        ];
        let (cnt, samples, errors, cancelled) =
            delete_local_metas_blocking(&items, false, 10, &ctrl);

        assert!(!cancelled);
        assert_eq!(cnt, 1);
        assert_eq!(samples, vec!["[-多余元数据] ok.nfo"]);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("blocked.nfo"));
        assert!(!ok_file.exists());
        assert!(blocked_dir.is_dir());
    }

    #[test]
    fn delete_local_metas_blocking_dry_run_preserves_files() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("keep.nfo");
        std::fs::write(&file, b"<movie/>").unwrap();

        let ctrl = JobControl::new();
        let items = vec![(file.clone(), "keep.nfo".to_string())];
        let (cnt, samples, errors, cancelled) = delete_local_metas_blocking(&items, true, 1, &ctrl);

        assert!(!cancelled);
        assert_eq!(cnt, 1);
        assert_eq!(samples.len(), 1);
        assert!(errors.is_empty());
        assert!(file.exists());
    }
}
