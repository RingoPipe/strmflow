use super::super::*;
use super::*;
use crate::models::*;
use std::sync::Arc;

#[tokio::test]
async fn test_spawn_reconcile_drive_duplicates_cancels_maint_lock_and_is_tracked() {
    use std::time::{Duration, Instant};

    let (_tmp_dir, db, coord) = open_test_coordinator("test.db");

    let acc = make_oauth_account("acc_rw", "WritableTest", "rw@test.local", false);
    db.upsert_account(&acc).await.unwrap();

    let drive_id = "drv_dedupe_cancel";
    let drive = make_drive_record(drive_id, &acc.id, "DedupeCancelDrive", "100");
    db.upsert_drive(&drive).await.unwrap();

    let maint_guard = coord
        .maintenance_lock_for_drive(drive_id)
        .lock_owned()
        .await;
    assert!(coord
        .spawn_reconcile_drive_duplicates(drive_id, DriveDedupeOptions::default())
        .await
        .unwrap());
    assert!(
        !coord
            .spawn_reconcile_drive_duplicates(drive_id, DriveDedupeOptions::default())
            .await
            .unwrap(),
        "duplicate spawn_reconcile_drive_duplicates must return Ok(false)"
    );

    let job_id = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.kind == "drive_dedupe" && j.target_id == drive_id)
        .expect("spawned drive_dedupe job must be active")
        .id;

    let started = Instant::now();
    coord.cancel_job(&job_id).unwrap();
    assert!(
        coord.drain_background_tasks(Duration::from_secs(2)).await,
        "spawned drive_dedupe must be tracked by drain_background_tasks and exit promptly on cancel"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "contended maintenance lock cancellation took {:?}",
        started.elapsed()
    );
    assert!(coord.list_active_jobs().is_empty());

    drop(maint_guard);
    coord.shutdown_log_writer().await;
}

#[tokio::test(start_paused = true)]
async fn test_dedupe_acquire_permit_cancellable_unblocks_when_permits_exhausted() {
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let held_permit = sem.clone().acquire_owned().await.unwrap();
    assert_eq!(sem.available_permits(), 0);

    let ctrl = Arc::new(JobControl::new());
    let sem_waiter = Arc::clone(&sem);
    let ctrl_waiter = Arc::clone(&ctrl);
    let started = Arc::new(tokio::sync::Notify::new());
    let started_bg = Arc::clone(&started);
    let waiter = tokio::spawn(async move {
        started_bg.notify_one();
        crate::engine::dedupe::acquire_permit_cancellable(&sem_waiter, Some(ctrl_waiter.as_ref()))
            .await
    });

    started.notified().await;
    tokio::time::advance(std::time::Duration::from_secs(5)).await;
    assert!(
        !waiter.is_finished(),
        "waiter should block while permits are exhausted and not cancelled"
    );

    ctrl.cancel();
    let res = tokio::time::timeout(std::time::Duration::from_secs(2), waiter)
        .await
        .expect("cancellation must unblock immediately even with 0 available permits")
        .unwrap()
        .unwrap();
    assert!(res.is_none(), "cancelled acquisition should return None");
    assert_eq!(sem.available_permits(), 0);

    drop(held_permit);
    assert_eq!(sem.available_permits(), 1);
}

#[tokio::test(start_paused = true)]
async fn test_dedupe_acquire_permit_cancellable_pauses_without_holding_permit() {
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let ctrl = Arc::new(JobControl::new());

    // Pausing before permit acquisition must park without consuming a permit
    ctrl.pause();
    let sem_waiter = Arc::clone(&sem);
    let ctrl_waiter = Arc::clone(&ctrl);
    let started1 = Arc::new(tokio::sync::Notify::new());
    let started1_bg = Arc::clone(&started1);
    let waiter = tokio::spawn(async move {
        started1_bg.notify_one();
        crate::engine::dedupe::acquire_permit_cancellable(&sem_waiter, Some(ctrl_waiter.as_ref()))
            .await
    });

    started1.notified().await;
    tokio::time::advance(std::time::Duration::from_secs(5)).await;
    assert!(
        !waiter.is_finished(),
        "waiter should stay parked while paused"
    );
    assert_eq!(
        sem.available_permits(),
        1,
        "paused waiter must not hold a semaphore permit"
    );

    ctrl.resume();
    let permit = tokio::time::timeout(std::time::Duration::from_secs(2), waiter)
        .await
        .expect("resumed waiter should acquire permit promptly")
        .unwrap()
        .unwrap()
        .expect("resumed waiter should return Some(permit)");
    assert_eq!(sem.available_permits(), 0);
    drop(permit);
    assert_eq!(sem.available_permits(), 1);

    // Pausing while waiting for an exhausted permit must drop the permit upon release and re-park
    let held_permit = sem.clone().acquire_owned().await.unwrap();
    let sem_waiter2 = Arc::clone(&sem);
    let ctrl_waiter2 = Arc::clone(&ctrl);
    let started2 = Arc::new(tokio::sync::Notify::new());
    let started2_bg = Arc::clone(&started2);
    let waiter2 = tokio::spawn(async move {
        started2_bg.notify_one();
        crate::engine::dedupe::acquire_permit_cancellable(&sem_waiter2, Some(ctrl_waiter2.as_ref()))
            .await
    });

    started2.notified().await;
    tokio::time::advance(std::time::Duration::from_secs(5)).await;
    assert!(!waiter2.is_finished());

    ctrl.pause();
    drop(held_permit);
    tokio::time::advance(std::time::Duration::from_secs(5)).await;
    assert!(
        !waiter2.is_finished(),
        "waiter paused during acquisition must drop the permit and re-park"
    );
    assert_eq!(
        sem.available_permits(),
        1,
        "dropped permit must be available while waiter is paused"
    );

    ctrl.cancel();
    let res2 = tokio::time::timeout(std::time::Duration::from_secs(2), waiter2)
        .await
        .expect("cancel must wake paused waiter promptly")
        .unwrap()
        .unwrap();
    assert!(res2.is_none());
    assert_eq!(sem.available_permits(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn test_dedupe_dry_run_respects_linked_job_control_cancellation() {
    let (_tmp_dir, _db, coord) = open_test_coordinator("test.db");

    let acc = make_oauth_account("acc_cancel", "ReadOnlyCancel", "rocancel@test.local", true);
    let drive = make_drive_record("drv_cancel", "acc_cancel", "CancelDrive", "100");

    let mk_dir = |id: &str, pid: &str, name: &str| make_dir_node("drv_cancel", id, pid, name, 100);
    let mk_file = |id: &str, pid: &str, name: &str, size: i64, md5: &str| {
        make_file_node("drv_cancel", id, pid, name, size, md5, 100)
    };

    let mut nodes = Vec::with_capacity(10_200);
    nodes.push(mk_dir("drv_cancel", "", "CancelDrive"));
    nodes.push(mk_dir("d_root", "drv_cancel", "Media"));
    for g in 0..50usize {
        let dir_a = format!("dir_{g}_a");
        let dir_b = format!("dir_{g}_b");
        let name = format!("Folder_{g:03}");
        nodes.push(mk_dir(&dir_a, "d_root", &name));
        nodes.push(mk_dir(&dir_b, "d_root", &name));
        nodes.push(mk_dir(&format!("empty_{g}"), &dir_a, "EmptyDir"));
        nodes.push(mk_file(
            &format!("dup_{g}_1"),
            &dir_a,
            "dup.mkv",
            4096,
            "md5_dup",
        ));
        nodes.push(mk_file(
            &format!("dup_{g}_2"),
            &dir_b,
            "dup.mkv",
            4096,
            "md5_dup",
        ));
        nodes.push(mk_file(&format!("zero_{g}"), &dir_b, "zero.mkv", 0, ""));
        for f in 0..195usize {
            nodes.push(mk_file(
                &format!("f_{g}_{f}"),
                &dir_a,
                &format!("item_{f:03}.mkv"),
                1024,
                "md5_item",
            ));
        }
    }

    let opts = DriveDedupeOptions {
        dry_run: true,
        path_prefix: "/".into(),
        merge_duplicate_dirs: true,
        dedupe_identical_files: true,
        clean_zero_byte_files: true,
        clean_empty_dirs: true,
        ..Default::default()
    };

    // Cancelling the parent JobControl before execution must propagate through the linked child
    // and abort all dry-run phases immediately.
    let parent_ctrl = Arc::new(JobControl::new());
    let child_ctrl = Arc::new(JobControl::new());
    parent_ctrl.link_child(&child_ctrl);
    parent_ctrl.cancel();

    let (report, _) = coord
        .execute_dedupe_on_nodes(crate::engine::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: make_dry_run_pool_config(
                vec![acc.clone()],
                PoolScheduleStrategy::LeastInflight,
                60,
            ),
            nodes_vec: nodes.clone(),
            opts: &opts,
            control: Some(child_ctrl.as_ref()),
            job_id: None,
        })
        .await
        .unwrap();

    assert_eq!(report.dirs_merged, 0);
    assert_eq!(report.children_moved, 0);
    assert_eq!(report.identical_files_trashed, 0);
    assert_eq!(report.zero_byte_files_trashed, 0);
    assert_eq!(report.empty_dirs_trashed, 0);
    assert!(report.remaining_duplicate_groups > 0);
    assert!(
        report.actions.iter().any(|a| a.kind == "cancelled"),
        "cancelled dry_run must record a cancelled action"
    );

    // Cancelling the parent JobControl concurrently while dry_run is running on spawn_blocking
    // must propagate to the internal linked child and stop without error.
    let live_parent = Arc::new(JobControl::new());
    let canceller_ctrl = Arc::clone(&live_parent);
    let canceller = tokio::spawn(async move {
        tokio::task::yield_now().await;
        canceller_ctrl.cancel();
    });

    let (mid_report, _) = coord
        .execute_dedupe_on_nodes(crate::engine::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: make_dry_run_pool_config(vec![acc], PoolScheduleStrategy::LeastInflight, 60),
            nodes_vec: nodes,
            opts: &opts,
            control: Some(live_parent.as_ref()),
            job_id: None,
        })
        .await
        .unwrap();
    canceller.await.unwrap();

    assert!(
        mid_report.actions.iter().any(|a| a.kind == "cancelled"),
        "concurrently cancelled dry_run must record a cancelled action"
    );
}
