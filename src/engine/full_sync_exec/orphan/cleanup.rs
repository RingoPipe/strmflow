use super::super::state::{FullSyncRunCtx, FullSyncRunState};
use super::approval::evaluate_orphan_delete_guard;
use crate::engine::{CircuitBreakerReason, SyncCoordinator, MAX_SAMPLE_ACTIONS};
use crate::job_control::JobControl;
use crate::metadata::gc_after_strms_deleted_batch;
use crate::models::{DownstreamChangeEvent, PendingApprovalBatch, SyncTask};
use anyhow::{anyhow, Result};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

pub(in crate::engine::full_sync_exec) async fn execute_or_guard_orphan_strms(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    expected_strm_count: usize,
    stale_strms: Vec<(PathBuf, PathBuf)>,
    state: &mut FullSyncRunState,
) -> Result<Option<(PendingApprovalBatch, CircuitBreakerReason)>> {
    let dry_run = ctx.dry_run;
    if let Some(pending) = evaluate_orphan_delete_guard(
        coord,
        task,
        dry_run,
        expected_strm_count,
        &stale_strms,
        state,
    )
    .await?
    {
        return Ok(Some(pending));
    }

    if stale_strms.is_empty() {
        return Ok(None);
    }

    let enable_gc = task.enable_paired_orphan_gc;
    let protect_subs = task.protect_subtitles_on_delete;
    let clean_empty = task.clean_empty_folders;
    let sample_room = MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len());
    let ctrl_bg = Arc::clone(ctx.task_ctrl);
    let (deleted_cnt, gc_cnt, sample_actions, del_events, del_errors, cancelled) =
        tokio::task::spawn_blocking(move || {
            delete_stale_strms_blocking(
                &stale_strms,
                enable_gc,
                protect_subs,
                clean_empty,
                dry_run,
                sample_room,
                &ctrl_bg,
            )
        })
        .await
        .map_err(|e| anyhow!("清理失效 STRM 任务异常: {e}"))?;

    if cancelled {
        state.was_cancelled = true;
    }
    state.stats.strm_deleted += deleted_cnt;
    state.stats.meta_deleted_or_gc += gc_cnt;
    state.stats.sample_actions.extend(sample_actions);
    state.stats.errors.extend(del_errors);
    state.downstream_events.extend(del_events);
    if !dry_run && deleted_cnt > 0 {
        let actual_net_deletes = deleted_cnt.saturating_sub(state.stats.strm_created);
        coord
            .record_task_deletes(&task.id, actual_net_deletes)
            .await?;
    }
    Ok(None)
}

fn delete_stale_strms_blocking(
    stale_strms: &[(PathBuf, PathBuf)],
    enable_gc: bool,
    protect_subs: bool,
    clean_empty: bool,
    dry_run: bool,
    sample_room: usize,
    ctrl: &JobControl,
) -> (
    usize,
    usize,
    Vec<String>,
    Vec<DownstreamChangeEvent>,
    Vec<String>,
    bool,
) {
    let mut del_cnt = 0usize;
    let mut gc_total = 0usize;
    let mut samples: Vec<String> = Vec::new();
    let mut events: Vec<DownstreamChangeEvent> = Vec::with_capacity(stale_strms.len());
    let mut errors: Vec<String> = Vec::new();
    let mut gc_batches_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    let mut cancelled = false;
    for (sp, m_strm_root) in stale_strms {
        if ctrl.is_cancelled() {
            cancelled = true;
            break;
        }
        if !dry_run {
            let io_sp = crate::path_utils::to_windows_io_path(sp);
            match std::fs::remove_file(io_sp.as_ref()) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    errors.push(format!("删除失效 STRM 失败 {}: {}", sp.display(), e));
                    continue;
                }
            }
        }
        del_cnt += 1;
        if samples.len() < sample_room {
            samples.push(format!("[-失效STRM] {}", sp.display()));
        }
        events.push(DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: String::new(),
            local_path: sp.to_string_lossy().to_string(),
            file_size: 0,
        });
        if enable_gc {
            gc_batches_by_root
                .entry(m_strm_root.clone())
                .or_default()
                .push(sp.clone());
        }
    }
    for (m_strm_root, batch_paths) in gc_batches_by_root {
        if ctrl.is_cancelled() {
            cancelled = true;
            break;
        }
        if let Ok(gc_list) = gc_after_strms_deleted_batch(
            &m_strm_root,
            &batch_paths,
            protect_subs,
            clean_empty,
            dry_run,
        ) {
            gc_total += gc_list.len();
        }
    }
    (del_cnt, gc_total, samples, events, errors, cancelled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_stale_strms_blocking_dry_run_preserves_files_and_caps_samples() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("strm");
        std::fs::create_dir_all(&root).unwrap();
        let s1 = root.join("a.strm");
        let s2 = root.join("b.strm");
        std::fs::write(&s1, b"u1").unwrap();
        std::fs::write(&s2, b"u2").unwrap();

        let ctrl = JobControl::new();
        let stale = vec![(s1.clone(), root.clone()), (s2.clone(), root)];
        let (del_cnt, gc_cnt, samples, events, errors, cancelled) =
            delete_stale_strms_blocking(&stale, true, true, false, true, 1, &ctrl);

        assert!(!cancelled);

        assert_eq!(del_cnt, 2);
        assert_eq!(gc_cnt, 0);
        assert_eq!(samples.len(), 1);
        assert_eq!(events.len(), 2);
        assert!(errors.is_empty());
        assert!(s1.exists());
        assert!(s2.exists());
    }

    #[test]
    fn delete_stale_strms_blocking_deletes_strms_and_runs_paired_gc() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("strm");
        let dir = root.join("Movie");
        std::fs::create_dir_all(&dir).unwrap();
        let strm = dir.join("Movie.strm");
        let nfo = dir.join("Movie.nfo");
        let srt = dir.join("Movie.zh.srt");
        std::fs::write(&strm, b"url").unwrap();
        std::fs::write(&nfo, b"<movie/>").unwrap();
        std::fs::write(&srt, b"sub").unwrap();

        let ctrl = JobControl::new();
        let stale = vec![(strm.clone(), root)];
        let (del_cnt, gc_cnt, samples, events, errors, cancelled) =
            delete_stale_strms_blocking(&stale, true, true, false, false, 10, &ctrl);

        assert!(!cancelled);

        assert_eq!(del_cnt, 1);
        assert_eq!(gc_cnt, 1);
        assert_eq!(samples.len(), 1);
        assert_eq!(events.len(), 1);
        assert!(errors.is_empty());
        assert!(!strm.exists());
        assert!(!nfo.exists());
        assert!(srt.exists());
    }

    #[test]
    fn delete_stale_strms_blocking_skips_missing_and_records_unremovable_without_gc() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("strm");
        let dir = root.join("Show");
        std::fs::create_dir_all(&dir).unwrap();

        // A directory at a .strm path cannot be removed by remove_file.
        let blocked_strm = dir.join("Blocked.strm");
        let paired_nfo = dir.join("Blocked.nfo");
        std::fs::create_dir(&blocked_strm).unwrap();
        std::fs::write(&paired_nfo, b"<episode/>").unwrap();
        let missing_strm = dir.join("AlreadyGone.strm");

        let ctrl = JobControl::new();
        let stale = vec![(missing_strm, root.clone()), (blocked_strm.clone(), root)];
        let (del_cnt, gc_cnt, samples, events, errors, cancelled) =
            delete_stale_strms_blocking(&stale, true, true, false, false, 10, &ctrl);

        assert!(!cancelled);

        assert_eq!(del_cnt, 0);
        assert_eq!(gc_cnt, 0);
        assert!(samples.is_empty());
        assert!(events.is_empty());
        assert_eq!(errors.len(), 1);
        assert!(blocked_strm.is_dir());
        assert!(paired_nfo.exists());
    }

    #[test]
    fn delete_stale_strms_blocking_stops_promptly_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("strm");
        let dir = root.join("Movie");
        std::fs::create_dir_all(&dir).unwrap();
        let strm = dir.join("Movie.strm");
        let nfo = dir.join("Movie.nfo");
        std::fs::write(&strm, b"url").unwrap();
        std::fs::write(&nfo, b"<movie/>").unwrap();

        let ctrl = JobControl::new();
        ctrl.cancel();
        let stale = vec![(strm.clone(), root)];
        let (del_cnt, gc_cnt, samples, events, errors, cancelled) =
            delete_stale_strms_blocking(&stale, true, false, false, false, 10, &ctrl);

        assert!(cancelled);
        assert_eq!(del_cnt, 0);
        assert_eq!(gc_cnt, 0);
        assert!(samples.is_empty());
        assert!(events.is_empty());
        assert!(errors.is_empty());
        assert!(strm.exists());
        assert!(nfo.exists());
    }
}
