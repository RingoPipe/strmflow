use super::super::execute_workflow;
use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::WorkflowDefinition;
use chrono::Utc;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use uuid::Uuid;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_workflow_cancel_interrupts_long_delay_and_releases_lock() {
    let (tmp_dir, db, coord) = make_test_coord("cancel_delay");

    let wf = WorkflowDefinition {
        id: "wf_cancel_delay".into(),
        name: "LongDelayCancel".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("wait", "delay", "HourDelay", json!({"seconds": 3600})),
            mk_node("after", "delay", "AfterDelay", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "wait"),
            mk_edge("e2", "wait", "out", "after"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let coord_run = coord.clone();
    let wf_run = wf.clone();
    let handle = tokio::spawn(async move {
        execute_workflow(
            &coord_run,
            &wf_run,
            "Manual",
            vec!["trig".into()],
            json!({}),
        )
        .await
    });

    let job_id = wait_for_workflow_job_id(&coord, &wf.id).await;
    // Wait deterministically until the executor has spawned the HourDelay node
    wait_for_workflow_job_condition(&coord, &wf.id, "HourDelay node active", |job| {
        job.phase.contains("HourDelay")
    })
    .await;

    let t_cancel = Instant::now();
    coord.cancel_job(&job_id).unwrap();

    let rec = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("cancelled workflow must terminate within 5 seconds")
        .unwrap()
        .unwrap();
    assert!(t_cancel.elapsed() < Duration::from_secs(5));
    assert_eq!(rec.status, "cancelled");

    let wait_run = rec.node_runs.iter().find(|r| r.node_id == "wait").unwrap();
    assert_eq!(wait_run.status, "cancelled");
    let after_run = rec.node_runs.iter().find(|r| r.node_id == "after").unwrap();
    assert_eq!(after_run.status, "skipped");

    let persisted = db.list_workflow_runs(&wf.id, 10).await.unwrap();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].status, "cancelled");

    // running_workflows lock must be released
    assert!(
        coord.try_mark_workflow_running(&wf.id),
        "running_workflows lock must be released after cancellation"
    );
    coord.unmark_workflow_running(&wf.id);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_workflow_pause_resume_and_cancel_while_paused() {
    let (tmp_dir, db, coord) = make_test_coord("pause_resume");

    let step1_entered = Arc::new(Notify::new());
    let step1_release = Arc::new(Notify::new());
    let step2_hits = Arc::new(AtomicUsize::new(0));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let s1_enter = Arc::clone(&step1_entered);
    let s1_rel = Arc::clone(&step1_release);
    let s2_hits = Arc::clone(&step2_hits);
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let s1_enter = Arc::clone(&s1_enter);
            let s1_rel = Arc::clone(&s1_rel);
            let s2_hits = Arc::clone(&s2_hits);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("GET /step1") {
                    s1_enter.notify_one();
                    s1_rel.notified().await;
                } else if req.starts_with("GET /step2") {
                    s2_hits.fetch_add(1, Ordering::SeqCst);
                }
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                    .await;
            });
        }
    });

    let wf = WorkflowDefinition {
        id: "wf_pause_resume".into(),
        name: "PauseResumeWf".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node(
                "step1",
                "http_request",
                "Step 1",
                json!({"url": format!("http://127.0.0.1:{}/step1", addr.port()), "method": "GET"}),
            ),
            mk_node(
                "step2",
                "http_request",
                "Step 2",
                json!({"url": format!("http://127.0.0.1:{}/step2", addr.port()), "method": "GET"}),
            ),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "step1"),
            mk_edge("e2", "step1", "out", "step2"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Pause holds newly ready step2 until resume_job is called
    let c1 = coord.clone();
    let w1 = wf.clone();
    let h1 = tokio::spawn(async move {
        execute_workflow(&c1, &w1, "Manual", vec!["trig".into()], json!({})).await
    });

    step1_entered.notified().await;
    let job_id_1 = wait_for_workflow_job_id(&coord, &wf.id).await;
    coord.pause_job(&job_id_1).unwrap();
    step1_release.notify_one();

    // Deterministically wait until step1 completes and the workflow enters paused state
    wait_for_workflow_job_condition(&coord, &wf.id, "paused after step1", |job| {
        job.phase == "工作流已暂停" && job.processed >= 2
    })
    .await;
    assert_eq!(
        step2_hits.load(Ordering::SeqCst),
        0,
        "newly ready step2 must remain held while workflow is paused"
    );

    coord.resume_job(&job_id_1).unwrap();
    let rec1 = tokio::time::timeout(Duration::from_secs(2), h1)
        .await
        .expect("resumed workflow must complete")
        .unwrap()
        .unwrap();
    assert_eq!(rec1.status, "success");
    assert_eq!(step2_hits.load(Ordering::SeqCst), 1);

    // Cancel cleanly wakes a paused workflow
    step2_hits.store(0, Ordering::SeqCst);
    let c2 = coord.clone();
    let w2 = wf.clone();
    let h2 = tokio::spawn(async move {
        execute_workflow(&c2, &w2, "Manual", vec!["trig".into()], json!({})).await
    });

    step1_entered.notified().await;
    let job_id_2 = wait_for_workflow_job_id(&coord, &wf.id).await;
    coord.pause_job(&job_id_2).unwrap();
    step1_release.notify_one();

    wait_for_workflow_job_condition(&coord, &wf.id, "paused before cancel", |job| {
        job.phase == "工作流已暂停" && job.processed >= 2
    })
    .await;
    assert_eq!(step2_hits.load(Ordering::SeqCst), 0);

    coord.cancel_job(&job_id_2).unwrap();
    let rec2 = tokio::time::timeout(Duration::from_secs(5), h2)
        .await
        .expect("cancel_job must wake paused workflow cleanly")
        .unwrap()
        .unwrap();
    assert_eq!(rec2.status, "cancelled");
    assert_eq!(step2_hits.load(Ordering::SeqCst), 0);
    let step2_run = rec2
        .node_runs
        .iter()
        .find(|r| r.node_id == "step2")
        .unwrap();
    assert_eq!(step2_run.status, "skipped");
    assert!(coord.try_mark_workflow_running(&wf.id));
    coord.unmark_workflow_running(&wf.id);

    server.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_job_control_link_child_and_active_job_guard_drop_cancels() {
    use crate::engine::JobControl;

    let parent = Arc::new(JobControl::new());
    let child = Arc::new(JobControl::new());
    let grandchild = Arc::new(JobControl::new());
    parent.link_child(&child);
    child.link_child(&grandchild);

    assert!(!child.is_cancelled());
    assert!(!grandchild.is_cancelled());

    let child_waiter = {
        let c = Arc::clone(&child);
        tokio::spawn(async move {
            c.cancelled().await;
        })
    };

    parent.cancel();
    assert!(child.is_cancelled());
    assert!(grandchild.is_cancelled());
    tokio::time::timeout(Duration::from_millis(200), child_waiter)
        .await
        .expect("child cancelled() waiter must wake promptly")
        .unwrap();

    // Linking a child to an already-cancelled parent must cancel immediately (no TOCTOU gap).
    let late_child = Arc::new(JobControl::new());
    parent.link_child(&late_child);
    assert!(late_child.is_cancelled());

    // Dropping an ActiveJobGuard must cancel its JobControl and linked children.
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_guard_drop_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let guard = coord.begin_job("task_sync", "t1", "Task 1", "Sync", "Running");
    let guard_ctrl = guard.control();
    let linked_child = Arc::new(JobControl::new());
    guard_ctrl.link_child(&linked_child);
    assert!(!guard_ctrl.is_cancelled());
    assert!(!linked_child.is_cancelled());

    drop(guard);
    assert!(guard_ctrl.is_cancelled());
    assert!(linked_child.is_cancelled());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_pause_as_final_node_completes_does_not_hang() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_pause_final_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let wf = WorkflowDefinition {
        id: "wf_pause_final".into(),
        name: "Pause Final Node Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node(
                "final_delay",
                "delay",
                "Final Delay",
                json!({"seconds": 0.15}),
            ),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "final_delay")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let coord_c = coord.clone();
    let wf_c = wf.clone();
    let handle = tokio::spawn(async move {
        execute_workflow(&coord_c, &wf_c, "Manual", vec!["trig".into()], json!({})).await
    });

    // Wait until the workflow job is active, then pause while the final node is in flight.
    let job_id = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(j) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "workflow" && j.target_id == "wf_pause_final")
            {
                break j.id;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("workflow job should become active");

    // Wait until `final_delay` is actively executing, then pause the workflow.
    wait_for_workflow_job_condition(&coord, "wf_pause_final", "Final Delay active", |job| {
        job.phase.contains("Final Delay")
    })
    .await;
    coord.pause_job(&job_id).unwrap();

    let rec = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("workflow must NOT hang when paused as the final node completes")
        .unwrap()
        .unwrap();

    assert_eq!(rec.status, "success");
    assert_eq!(
        rec.node_runs
            .iter()
            .find(|r| r.node_id == "final_delay")
            .map(|r| r.status.as_str()),
        Some("success")
    );
    assert!(
        !coord.has_active_work(),
        "workflow guards and active job must be released after completion"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
