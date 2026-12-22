mod common;

use common::{drive_folder_json, drive_video_json, MockResponse, TestHarness};
use serde_json::json;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use strmflow::filemanager::{delete_items, list_directory, FmDeleteReq, FmListQuery};
use strmflow::models::{CloudNode, FileManagerRoot};
use tokio::sync::Notify;

fn make_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    is_dir: bool,
    size: i64,
) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".to_string()
        } else {
            "video/x-matroska".to_string()
        },
        is_dir,
        size,
        md5_checksum: if is_dir {
            String::new()
        } else {
            format!("md5_{}", id)
        },
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

const PROBE_INTERVAL: Duration = Duration::from_millis(15);
const MAX_PROBE_GAP_MS: u64 = 600;

/// Spawns a 15ms timer probe on the current single-worker runtime,
/// synchronizing startup, ticks, and shutdown via `Notify` without busy-spinning.
struct TimerProbe {
    stop: Arc<Notify>,
    tick_notify: Arc<Notify>,
    ticks: Arc<AtomicUsize>,
    max_gap_ms: Arc<AtomicU64>,
    handle: tokio::task::JoinHandle<()>,
}

impl TimerProbe {
    async fn start() -> Self {
        let ready = Arc::new(Notify::new());
        let stop = Arc::new(Notify::new());
        let tick_notify = Arc::new(Notify::new());
        let ticks = Arc::new(AtomicUsize::new(0));
        let max_gap_ms = Arc::new(AtomicU64::new(0));

        let ready_c = Arc::clone(&ready);
        let stop_c = Arc::clone(&stop);
        let tick_notify_c = Arc::clone(&tick_notify);
        let ticks_c = Arc::clone(&ticks);
        let max_gap_c = Arc::clone(&max_gap_ms);

        let handle = tokio::spawn(async move {
            let mut interval = tokio::time::interval(PROBE_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            interval.tick().await;
            ready_c.notify_one();
            let mut last = Instant::now();
            loop {
                tokio::select! {
                    biased;
                    _ = stop_c.notified() => break,
                    _ = interval.tick() => {
                        let now = Instant::now();
                        let gap = now.duration_since(last).as_millis() as u64;
                        last = now;
                        ticks_c.fetch_add(1, Ordering::Relaxed);
                        max_gap_c.fetch_max(gap, Ordering::Relaxed);
                        tick_notify_c.notify_waiters();
                    }
                }
            }
        });

        ready.notified().await;
        Self {
            stop,
            tick_notify,
            ticks,
            max_gap_ms,
            handle,
        }
    }

    fn ticks(&self) -> usize {
        self.ticks.load(Ordering::Relaxed)
    }

    async fn wait_for_tick_after(&self, baseline: usize) -> usize {
        loop {
            let current = self.ticks.load(Ordering::Relaxed);
            if current > baseline {
                return current;
            }
            let notified = self.tick_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let current = self.ticks.load(Ordering::Relaxed);
            if current > baseline {
                return current;
            }
            notified.await;
        }
    }

    async fn stop(self) -> (usize, u64) {
        self.stop.notify_one();
        self.handle.await.expect("timer probe panicked");
        (
            self.ticks.load(Ordering::Relaxed),
            self.max_gap_ms.load(Ordering::Relaxed),
        )
    }
}

#[tokio::test(flavor = "current_thread")]
async fn list_directory_and_delete_items_do_not_block_single_worker_timer() {
    let h = TestHarness::new().await;
    let media_tmp = tempfile::tempdir().unwrap();
    let allowed_root = media_tmp.path().join("media_root");
    std::fs::create_dir_all(&allowed_root).unwrap();

    let mut cfg = h.db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "fm-test-root".into(),
        name: "TestRoot".into(),
        path: allowed_root.to_string_lossy().to_string(),
    });
    h.db.save_config(&cfg).await.unwrap();

    // Populate a sizeable local tree with 300 .strm files so list_directory and delete_items
    // exercise real read_dir / WalkDir / remove_dir_all work on the blocking pool.
    let big_dir = allowed_root.join("LargeShow");
    std::fs::create_dir_all(&big_dir).unwrap();
    for i in 0..300 {
        std::fs::write(
            big_dir.join(format!("Episode_{:04}.strm", i)),
            format!("http://127.0.0.1:5244/d/Show/Episode_{:04}.mkv\n", i),
        )
        .unwrap();
    }

    let probe = TimerProbe::start().await;
    let ticks_before_list = probe.ticks();

    let list_q = FmListQuery {
        medium: "local".into(),
        drive_id: String::new(),
        path: big_dir.to_string_lossy().to_string(),
        folder_id: String::new(),
        live: false,
    };
    let listed = list_directory(&h.coord, &list_q).await.unwrap();
    assert_eq!(listed.entries.len(), 300);

    let ticks_after_list = probe.wait_for_tick_after(ticks_before_list).await;
    assert!(
        ticks_after_list > ticks_before_list,
        "Tokio timer probe must make progress during list_directory"
    );

    let del_req = FmDeleteReq {
        medium: "local".into(),
        drive_id: String::new(),
        item_ids: vec![big_dir.to_string_lossy().to_string()],
    };
    let del_res = delete_items(&h.coord, &del_req).await.unwrap();
    assert_eq!(del_res.succeeded, 1);
    assert_eq!(del_res.failed, 0);
    assert!(!big_dir.exists());

    let _ = probe.wait_for_tick_after(ticks_after_list).await;
    let (ticks_after_delete, observed_max_gap) = probe.stop().await;
    assert!(
        ticks_after_delete > ticks_after_list,
        "Tokio timer probe must make progress during delete_items"
    );
    assert!(
        observed_max_gap < MAX_PROBE_GAP_MS,
        "Single-worker probe gap too high ({} ms), indicating blocking I/O on worker thread",
        observed_max_gap
    );
}

#[tokio::test(flavor = "current_thread")]
async fn apply_changes_to_task_does_not_block_single_worker_timer() {
    let h = TestHarness::new().await;
    let _acc = h.seed_account("acc_nb").await;
    let drv = h.seed_drive("drv_nb", "acc_nb", "tok_1").await;
    let _task = h.seed_task("task_nb", "drv_nb", "/MediaDrive/Shows").await;

    // Seed initial cloud tree in DB: /MediaDrive/Shows/OldShow/S01E01.mkv + /MediaDrive/Shows/KeepShow/S01E01.mkv
    h.db.replace_drive_tree(
        &drv,
        &[
            make_node("f_shows", "drv_nb", "drv_nb", "Shows", true, 0),
            make_node("f_old", "drv_nb", "f_shows", "OldShow", true, 0),
            make_node(
                "v_old_1",
                "drv_nb",
                "f_old",
                "OldShow - S01E01.mkv",
                false,
                1024,
            ),
            make_node("f_keep", "drv_nb", "f_shows", "KeepShow", true, 0),
            make_node(
                "v_del_single",
                "drv_nb",
                "f_keep",
                "KeepShow - S01E01.mkv",
                false,
                1024,
            ),
        ],
    )
    .await
    .unwrap();

    // Seed local disk files to be deleted (folder subtree + single STRM + paired NFO)
    let old_show_dir = h.strm_dir.join("OldShow");
    std::fs::create_dir_all(&old_show_dir).unwrap();
    for i in 0..80 {
        std::fs::write(
            old_show_dir.join(format!("OldShow - S01E{:02}.strm", i)),
            "http://127.0.0.1:5244/d/old.mkv",
        )
        .unwrap();
    }
    let keep_dir = h.strm_dir.join("KeepShow");
    std::fs::create_dir_all(&keep_dir).unwrap();
    let del_strm = keep_dir.join("KeepShow - S01E01.strm");
    let del_nfo = keep_dir.join("KeepShow - S01E01.nfo");
    std::fs::write(&del_strm, "http://127.0.0.1:5244/d/keep1.mkv").unwrap();
    std::fs::write(&del_nfo, "<episodedetails/>").unwrap();

    // Prepare incremental change batch:
    // 1. Delete folder OldShow (smart_delete_local_folder_subtree_async)
    // 2. Delete file KeepShow - S01E01.mkv (tokio::fs::remove_file + gc_after_strms_deleted_batch_async)
    // 3. Create 40 new videos under KeepShow (write_strm_if_changed_async)
    let mut changes = vec![
        json!({
            "fileId": "f_old",
            "removed": true
        }),
        json!({
            "fileId": "v_del_single",
            "removed": true
        }),
        json!({
            "fileId": "f_keep",
            "removed": false,
            "file": drive_folder_json("f_keep", "f_shows", "KeepShow")
        }),
    ];
    for i in 2..=41 {
        let fid = format!("v_new_{}", i);
        let fname = format!("KeepShow - S01E{:02}.mkv", i);
        changes.push(json!({
            "fileId": fid,
            "removed": false,
            "file": drive_video_json(&fid, "f_keep", &fname, 2048)
        }));
    }

    h.mock.push_changes(MockResponse::ok(json!({
        "changes": changes,
        "newStartPageToken": "tok_2"
    })));

    let probe = TimerProbe::start().await;
    let ticks_before = probe.ticks();

    let results = h
        .coord
        .run_drive_incremental_sync("drv_nb", "TestIncremental", false)
        .await
        .unwrap();
    assert_eq!(results.len(), 1);
    let stats = &results[0];
    assert_eq!(stats.strm_created, 40);
    assert!(stats.folders_fast_deleted >= 1);
    assert!(!old_show_dir.exists());
    assert!(!del_strm.exists());
    assert!(!del_nfo.exists());
    assert!(keep_dir.join("KeepShow - S01E02.strm").exists());

    let _ = probe.wait_for_tick_after(ticks_before).await;
    let (ticks_after, observed_max_gap) = probe.stop().await;

    assert!(
        ticks_after > ticks_before,
        "Tokio timer probe must make progress during incremental sync batch"
    );
    assert!(
        observed_max_gap < MAX_PROBE_GAP_MS,
        "Single-worker probe gap too high ({} ms) during apply_changes_to_task",
        observed_max_gap
    );
}

#[cfg(unix)]
#[tokio::test]
async fn local_filemanager_endpoints_enforce_canonical_confinement_and_reject_escaping_symlinks() {
    use std::os::unix::fs::symlink;
    use strmflow::filemanager::{
        open_raw_stream, preview_file, save_file_content, transfer_items, FmPreviewQuery,
        FmSaveContentReq, FmTransferReq, ACCESS_DENIED_PREFIX,
    };

    let h = TestHarness::new().await;
    let media_tmp = tempfile::tempdir().unwrap();
    let allowed_root = media_tmp.path().join("media_root");
    let outside_dir = media_tmp.path().join("outside_secret");
    std::fs::create_dir_all(&allowed_root).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    let outside_file = outside_dir.join("secret.txt");
    std::fs::write(&outside_file, "TOP_SECRET").unwrap();

    let mut cfg = h.db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "fm-confine-root".into(),
        name: "ConfineRoot".into(),
        path: allowed_root.to_string_lossy().to_string(),
    });
    h.db.save_config(&cfg).await.unwrap();

    // Create an escaping file symlink and a dir containing an escaping symlink inside allowed_root
    let escape_link = allowed_root.join("escape.txt");
    symlink(&outside_file, &escape_link).unwrap();

    let nested_dir = allowed_root.join("nested_with_escape");
    std::fs::create_dir_all(&nested_dir).unwrap();
    symlink(&outside_file, nested_dir.join("inner_escape.txt")).unwrap();

    let copy_dst = allowed_root.join("dst_dir");
    std::fs::create_dir_all(&copy_dst).unwrap();

    // 1. list_directory hides escaping symlink & rejects outside_dir
    let list_ok = list_directory(
        &h.coord,
        &FmListQuery {
            medium: "local".into(),
            drive_id: String::new(),
            path: allowed_root.to_string_lossy().to_string(),
            folder_id: String::new(),
            live: false,
        },
    )
    .await
    .unwrap();
    assert!(
        !list_ok.entries.iter().any(|e| e.name == "escape.txt"),
        "list_directory must not expose escaping symlinks"
    );
    let list_outside = list_directory(
        &h.coord,
        &FmListQuery {
            medium: "local".into(),
            drive_id: String::new(),
            path: outside_dir.to_string_lossy().to_string(),
            folder_id: String::new(),
            live: false,
        },
    )
    .await;
    assert!(list_outside
        .unwrap_err()
        .to_string()
        .contains(ACCESS_DENIED_PREFIX));

    // 2. delete_items rejects escaping symlink & directory containing escaping symlink
    let del_link_err = delete_items(
        &h.coord,
        &FmDeleteReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![escape_link.to_string_lossy().to_string()],
        },
    )
    .await;
    assert!(del_link_err
        .unwrap_err()
        .to_string()
        .contains(ACCESS_DENIED_PREFIX));
    let del_tree_err = delete_items(
        &h.coord,
        &FmDeleteReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![nested_dir.to_string_lossy().to_string()],
        },
    )
    .await;
    assert!(del_tree_err
        .unwrap_err()
        .to_string()
        .contains(ACCESS_DENIED_PREFIX));
    assert!(outside_file.exists());

    // 3. transfer_items (copy & move) rejects directory containing escaping symlink
    let copy_err = transfer_items(
        &h.coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_path: copy_dst.to_string_lossy().to_string(),
            dst_folder_id: String::new(),
            item_ids: vec![nested_dir.to_string_lossy().to_string()],
            delete_source: false,
        },
        false,
    )
    .await;
    assert!(copy_err
        .unwrap_err()
        .to_string()
        .contains(ACCESS_DENIED_PREFIX));

    // 4. preview_file, save_file_content, and open_raw_stream reject escaping symlink & outside path
    let preview_err = preview_file(
        &h.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: escape_link.to_string_lossy().to_string(),
        },
    )
    .await;
    assert!(preview_err
        .unwrap_err()
        .to_string()
        .contains(ACCESS_DENIED_PREFIX));

    let save_err = save_file_content(
        &h.coord,
        &FmSaveContentReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: outside_file.to_string_lossy().to_string(),
            content: "pwned".into(),
        },
    )
    .await;
    assert!(save_err
        .unwrap_err()
        .to_string()
        .contains(ACCESS_DENIED_PREFIX));
    assert_eq!(
        std::fs::read_to_string(&outside_file).unwrap(),
        "TOP_SECRET"
    );

    let raw_err = open_raw_stream(
        &h.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: escape_link.to_string_lossy().to_string(),
        },
    )
    .await;
    assert!(raw_err
        .unwrap_err()
        .to_string()
        .contains(ACCESS_DENIED_PREFIX));
}
