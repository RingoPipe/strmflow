mod concurrency_timeouts;
mod dag_events;
mod error_shutdown;
mod gated_drive_cancel;
mod lifecycle_cancel;
mod persistence;

use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{WorkflowEdge, WorkflowErrorPolicy, WorkflowNode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

pub(super) fn mk_node(
    id: &str,
    kind: &str,
    label: &str,
    config: serde_json::Value,
) -> WorkflowNode {
    WorkflowNode {
        id: id.into(),
        kind: kind.into(),
        label: label.into(),
        x: 0.0,
        y: 0.0,
        config,
        on_error: WorkflowErrorPolicy::Stop,
    }
}

pub(super) fn mk_edge(id: &str, source: &str, source_port: &str, target: &str) -> WorkflowEdge {
    WorkflowEdge {
        id: id.into(),
        source: source.into(),
        source_port: source_port.into(),
        target: target.into(),
    }
}

pub(super) async fn spawn_502_server(
    hits: Arc<AtomicUsize>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            hits.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let body = "TOP_SECRET_WORKFLOW_UPSTREAM_BODY_7777";
            let resp = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });
    (addr, handle)
}

pub(super) fn make_test_coord(prefix: &str) -> (std::path::PathBuf, Database, SyncCoordinator) {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_{}_{}",
        prefix,
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
    let dispatcher = IntegrationDispatcher::new_with_policy(false, &[]).unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);
    (tmp_dir, db, coord)
}

pub(super) async fn wait_for_workflow_job_id(coord: &SyncCoordinator, wf_id: &str) -> String {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(job) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "workflow" && j.target_id == wf_id)
            {
                assert!(job.can_pause, "workflow job must allow pause");
                assert!(job.can_cancel, "workflow job must allow cancel");
                return job.id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("workflow job did not appear in active_jobs")
}

pub(super) async fn wait_for_workflow_job_condition<F>(
    coord: &SyncCoordinator,
    wf_id: &str,
    desc: &str,
    mut predicate: F,
) where
    F: FnMut(&crate::models::ActiveJob) -> bool,
{
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(job) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "workflow" && j.target_id == wf_id)
            {
                if predicate(&job) {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for workflow job condition: {}", desc));
}

pub(super) async fn spawn_concurrency_tracking_server(
    hold: Duration,
) -> (
    std::net::SocketAddr,
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let active = Arc::new(AtomicUsize::new(0));
    let max_active = Arc::new(AtomicUsize::new(0));
    let total_hits = Arc::new(AtomicUsize::new(0));

    let a_srv = Arc::clone(&active);
    let m_srv = Arc::clone(&max_active);
    let t_srv = Arc::clone(&total_hits);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let a = Arc::clone(&a_srv);
            let m = Arc::clone(&m_srv);
            let t = Arc::clone(&t_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let cur = a.fetch_add(1, Ordering::SeqCst) + 1;
                m.fetch_max(cur, Ordering::SeqCst);
                t.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(hold).await;
                a.fetch_sub(1, Ordering::SeqCst);
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok",
                    )
                    .await;
            });
        }
    });
    (addr, active, max_active, total_hits, handle)
}
