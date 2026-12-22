use super::test_google_account;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use crate::metadata_transfer::{
    MetaUploadItem, MetaUploadOptions, MetaWritePool, MetadataTransferPipeline, UploadPreloadBudget,
};
use crate::models::PoolScheduleStrategy;
use axum::http::StatusCode;
use axum::routing::post;
use axum::Router;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn test_upload_preload_budget_enforces_per_file_and_batch_caps() {
    let tmp = tempfile::tempdir().unwrap();
    let small_a = tmp.path().join("a.nfo");
    let small_b = tmp.path().join("b.nfo");
    let small_c = tmp.path().join("c.nfo");
    let oversized = tmp.path().join("track.sup");
    let tiny = tmp.path().join("tiny.nfo");

    std::fs::write(&small_a, vec![b'a'; 60]).unwrap();
    std::fs::write(&small_b, vec![b'b'; 60]).unwrap();
    std::fs::write(&small_c, vec![b'c'; 60]).unwrap();
    std::fs::write(&oversized, vec![b'x'; 80]).unwrap();
    std::fs::write(&tiny, vec![b't'; 10]).unwrap();

    let mut budget = UploadPreloadBudget::new(64, 130);

    // Oversized single file exceeds per-file cap (80 > 64): falls back to None without
    // consuming the cumulative batch budget.
    assert!(budget.try_preload_file(&oversized).is_none());
    assert_eq!(budget.remaining_bytes(), 130);

    // First two small files fit within both per-file (60 <= 64) and batch (120 <= 130) caps.
    assert_eq!(budget.try_preload_file(&small_a).unwrap(), vec![b'a'; 60]);
    assert_eq!(budget.remaining_bytes(), 70);
    assert_eq!(budget.try_preload_file(&small_b).unwrap(), vec![b'b'; 60]);
    assert_eq!(budget.remaining_bytes(), 10);

    // Third 60-byte file exceeds remaining batch budget (60 > 10): falls back to None.
    assert!(budget.try_preload_file(&small_c).is_none());
    assert_eq!(budget.remaining_bytes(), 10);

    // A tiny file that still fits the remaining 10 bytes succeeds and exhausts the budget.
    assert_eq!(budget.try_preload_file(&tiny).unwrap(), vec![b't'; 10]);
    assert_eq!(budget.remaining_bytes(), 0);

    // Once exhausted, even a 0-byte file falls back to None.
    let empty = tmp.path().join("empty.nfo");
    std::fs::write(&empty, b"").unwrap();
    assert!(budget.try_preload_file(&empty).is_none());
}

#[tokio::test]
async fn test_upload_batch_cancellation_aborts_inflight_tasks_promptly() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let entered_srv = Arc::clone(&entered);
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let router = Router::new().route(
        "/upload/drive/v3/files",
        post(move || {
            let entered = Arc::clone(&entered_srv);
            let hits = Arc::clone(&hits_srv);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                entered.notify_one();
                tokio::time::sleep(Duration::from_secs(30)).await;
                (StatusCode::OK, r#"{"id":"late"}"#)
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_upload_cancel.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    let mut acc = test_google_account("meta-up-cancel");
    acc.read_only_lock = false;
    hub.seed_test_access_token(&acc.id, "tok-up-cancel");

    let mut items = Vec::new();
    for i in 0..4 {
        let src = tmp.path().join(format!("item_{}.nfo", i));
        std::fs::write(&src, b"<nfo>payload</nfo>").unwrap();
        items.push(MetaUploadItem {
            drive_id: "drv_test".into(),
            parent_id: "p1".into(),
            existing_file_id: None,
            file_name: format!("item_{}.nfo", i),
            rel_path: format!("Show/item_{}.nfo", i),
            src,
            preloaded_bytes: None,
        });
    }
    let write_pool = MetaWritePool {
        accounts: Arc::new(vec![acc]),
        pool_key: "pool_up_cancel".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };
    let pipeline = MetadataTransferPipeline::new(hub, db);
    let ctrl = Arc::new(JobControl::new());
    let ctrl_c = Arc::clone(&ctrl);
    let entered_c = Arc::clone(&entered);
    tokio::spawn(async move {
        entered_c.notified().await;
        ctrl_c.cancel();
    });

    let started = Instant::now();
    let outcome = pipeline
        .upload_batch(
            items,
            &write_pool,
            MetaUploadOptions {
                concurrency: 2,
                use_resumable: false,
                upsert_node_immediately: false,
                control: Some(ctrl),
            },
        )
        .await;

    assert!(
        outcome.was_cancelled,
        "upload_batch must mark was_cancelled"
    );
    assert!(outcome.uploaded_items.is_empty());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "upload_batch must abort in-flight uploads promptly (elapsed {:?})",
        started.elapsed()
    );
    assert!(hits.load(Ordering::SeqCst) >= 1);
}
