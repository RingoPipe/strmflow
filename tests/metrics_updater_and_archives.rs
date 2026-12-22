use axum::body::to_bytes;
use std::sync::Arc;
use std::time::Duration;
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use strmflow::filemanager::{prepare_archive_plan, stream_prepared_archive, FmDownloadArchiveReq};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::metrics::{
    install_prometheus_recorder, record_background_error, record_updater_apply,
    record_updater_check, record_updater_restart_lease_expiration, updater_channel_label,
    ArchiveDownloadGuard,
};
use strmflow::models::FileManagerRoot;
use strmflow::updater::UpdateCapability;

async fn build_test_coordinator(
    data_dir: &std::path::Path,
    media_dir: &std::path::Path,
) -> SyncCoordinator {
    let db = Database::open(&data_dir.join("metrics_test.db")).expect("open test db");
    let mut cfg = db.load_config().expect("load default config");
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "fmroot-metrics".to_string(),
        name: "Metrics Media".to_string(),
        path: media_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.expect("save test config");
    let gdrive = GoogleDriveHub::new("", 4.0).expect("create test gdrive hub");
    let dispatcher = IntegrationDispatcher::new().expect("create test dispatcher");
    SyncCoordinator::new(db, gdrive, dispatcher)
        .with_disk_logging_disabled()
        .with_allowed_local_roots(vec![media_dir.to_path_buf()])
}

fn assert_updater_metrics(handle: &metrics_exporter_prometheus::PrometheusHandle) {
    record_updater_check("stable", "update_available", Duration::from_millis(45));
    record_updater_check("dev", "up_to_date", Duration::from_millis(30));
    record_updater_check("unexpected-branch-name", "error", Duration::from_millis(12));
    record_background_error("updater", "scheduled_check");

    record_updater_apply(
        UpdateCapability::DockerSocket.as_metric_label(),
        "started",
        Duration::from_millis(250),
    );
    record_updater_apply(
        UpdateCapability::DockerSocket.as_metric_label(),
        "noop",
        Duration::from_millis(80),
    );
    record_updater_apply(
        UpdateCapability::DockerManual.as_metric_label(),
        "rejected",
        Duration::from_millis(5),
    );
    record_updater_apply(
        UpdateCapability::NativeBinary.as_metric_label(),
        "error",
        Duration::from_millis(110),
    );
    record_updater_apply(
        UpdateCapability::WatchtowerApi.as_metric_label(),
        "started",
        Duration::from_millis(95),
    );
    record_updater_restart_lease_expiration();

    let snapshot = handle.render();
    assert!(snapshot.contains("# HELP strmflow_updater_checks_total "));
    assert!(snapshot.contains("# TYPE strmflow_updater_checks_total counter"));
    assert!(snapshot.contains(
        r#"strmflow_updater_checks_total{channel="stable",outcome="update_available"} 1"#
    ));
    assert!(
        snapshot.contains(r#"strmflow_updater_checks_total{channel="dev",outcome="up_to_date"} 1"#)
    );
    assert!(
        snapshot.contains(r#"strmflow_updater_checks_total{channel="stable",outcome="error"} 1"#)
    );
    assert!(!snapshot.contains("unexpected-branch-name"));

    assert!(snapshot.contains("# HELP strmflow_updater_check_duration_seconds "));
    assert!(snapshot.contains("# TYPE strmflow_updater_check_duration_seconds histogram"));
    assert!(snapshot.contains(
        r#"strmflow_updater_check_duration_seconds_count{channel="stable",outcome="update_available"} 1"#
    ));

    assert!(snapshot.contains("# HELP strmflow_updater_applies_total "));
    assert!(snapshot.contains("# TYPE strmflow_updater_applies_total counter"));
    assert!(snapshot.contains(
        r#"strmflow_updater_applies_total{capability="docker_socket",outcome="started"} 1"#
    ));
    assert!(snapshot.contains(
        r#"strmflow_updater_applies_total{capability="docker_socket",outcome="noop"} 1"#
    ));
    assert!(snapshot.contains(
        r#"strmflow_updater_applies_total{capability="docker_manual",outcome="rejected"} 1"#
    ));
    assert!(snapshot.contains(
        r#"strmflow_updater_applies_total{capability="native_binary",outcome="error"} 1"#
    ));
    assert!(snapshot.contains(
        r#"strmflow_updater_applies_total{capability="watchtower_api",outcome="started"} 1"#
    ));

    assert!(snapshot.contains("# HELP strmflow_updater_apply_duration_seconds "));
    assert!(snapshot.contains("# TYPE strmflow_updater_apply_duration_seconds histogram"));
    assert!(snapshot.contains(
        r#"strmflow_updater_apply_duration_seconds_count{capability="docker_socket",outcome="started"} 1"#
    ));

    assert!(snapshot.contains("strmflow_updater_restart_lease_expirations_total 1"));
    assert!(snapshot.contains(
        r#"strmflow_background_errors_total{component="updater",kind="scheduled_check"} 1"#
    ));
}

fn assert_raii_archive_guard_cleanup(handle: &metrics_exporter_prometheus::PrometheusHandle) {
    let guard_store = ArchiveDownloadGuard::new("zip_store", "full");
    guard_store.byte_tracker().add(2048);
    let while_active = handle.render();
    assert!(while_active.contains("# HELP strmflow_archive_downloads_active "));
    assert!(while_active.contains("# TYPE strmflow_archive_downloads_active gauge"));
    assert!(while_active.contains(r#"strmflow_archive_downloads_active{format="zip_store"} 1"#));
    drop(guard_store);

    let after_drop = handle.render();
    assert!(after_drop.contains(r#"strmflow_archive_downloads_active{format="zip_store"} 0"#));
    assert!(after_drop.contains(
        r#"strmflow_archive_downloads_total{format="zip_store",mode="full",outcome="error"} 1"#
    ));
    assert!(
        after_drop.contains(r#"strmflow_archive_download_bytes_total{format="zip_store"} 2048"#)
    );

    let panic_res = std::panic::catch_unwind(|| {
        let guard_gz = ArchiveDownloadGuard::new("tar_gz", "full");
        guard_gz.byte_tracker().add(512);
        panic!("simulated producer panic");
    });
    assert!(panic_res.is_err());

    let after_panic = handle.render();
    assert!(after_panic.contains(r#"strmflow_archive_downloads_active{format="tar_gz"} 0"#));
    assert!(after_panic.contains(
        r#"strmflow_archive_downloads_total{format="tar_gz",mode="full",outcome="error"} 1"#
    ));
    assert!(after_panic.contains(r#"strmflow_archive_download_bytes_total{format="tar_gz"} 512"#));
}

async fn assert_streaming_archive_telemetry(
    handle: &metrics_exporter_prometheus::PrometheusHandle,
) {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).expect("create data dir");
    std::fs::create_dir_all(&media_dir).expect("create media dir");

    let small_file = media_dir.join("clip.bin");
    std::fs::write(&small_file, vec![0x42u8; 4096]).expect("write small file");

    let large_file = media_dir.join("large.bin");
    let large_payload: Vec<u8> = (0..(2 * 1024 * 1024))
        .map(|i| ((i * 31 + 7) % 251) as u8)
        .collect();
    std::fs::write(&large_file, &large_payload).expect("write large file");

    let coord = build_test_coordinator(&data_dir, &media_dir).await;

    let tar_req = FmDownloadArchiveReq {
        medium: "local".to_string(),
        drive_id: String::new(),
        item_ids: vec![small_file.to_string_lossy().to_string()],
        format: "tar".to_string(),
        archive_name: Some("sample".to_string()),
    };
    let tar_plan = Arc::new(
        prepare_archive_plan(&coord, &tar_req)
            .await
            .expect("prepare tar archive plan"),
    );

    let full_stream =
        stream_prepared_archive(coord.clone(), Arc::clone(&tar_plan), None, false, None)
            .expect("spawn full tar stream");
    let full_bytes = to_bytes(full_stream.body, 1024 * 1024)
        .await
        .expect("read full tar body");
    assert!(!full_bytes.is_empty());

    let range_stream = stream_prepared_archive(
        coord.clone(),
        Arc::clone(&tar_plan),
        Some("bytes=0-1023"),
        false,
        None,
    )
    .expect("spawn range tar stream");
    let range_bytes = to_bytes(range_stream.body, 1024 * 1024)
        .await
        .expect("read range tar body");
    assert_eq!(range_bytes.len(), 1024);

    let zip_req = FmDownloadArchiveReq {
        medium: "local".to_string(),
        drive_id: String::new(),
        item_ids: vec![large_file.to_string_lossy().to_string()],
        format: "zip".to_string(),
        archive_name: Some("aborted".to_string()),
    };
    let zip_plan = Arc::new(
        prepare_archive_plan(&coord, &zip_req)
            .await
            .expect("prepare zip archive plan"),
    );
    let aborted_stream = stream_prepared_archive(coord.clone(), zip_plan, None, false, None)
        .expect("spawn zip stream");
    drop(aborted_stream.body);

    assert!(
        coord.drain_background_tasks(Duration::from_secs(5)).await,
        "archive producer tasks must drain promptly"
    );

    let snapshot = handle.render();
    assert!(snapshot.contains("# HELP strmflow_archive_downloads_total "));
    assert!(snapshot.contains("# TYPE strmflow_archive_downloads_total counter"));
    assert!(snapshot.contains("# HELP strmflow_archive_download_bytes_total "));
    assert!(snapshot.contains("# TYPE strmflow_archive_download_bytes_total counter"));
    assert!(snapshot.contains("# HELP strmflow_archive_download_duration_seconds "));
    assert!(snapshot.contains("# TYPE strmflow_archive_download_duration_seconds histogram"));

    assert!(snapshot.contains(r#"strmflow_archive_downloads_active{format="tar"} 0"#));
    assert!(snapshot.contains(
        r#"strmflow_archive_downloads_total{format="tar",mode="full",outcome="completed"} 1"#
    ));
    assert!(snapshot.contains(
        r#"strmflow_archive_downloads_total{format="tar",mode="range",outcome="completed"} 1"#
    ));
    assert!(snapshot.contains(
        r#"strmflow_archive_download_duration_seconds_count{format="tar",mode="full",outcome="completed"} 1"#
    ));
    assert!(snapshot.contains(
        r#"strmflow_archive_download_duration_seconds_count{format="tar",mode="range",outcome="completed"} 1"#
    ));
    let expected_tar_bytes = (full_bytes.len() + range_bytes.len()) as u64;
    assert!(snapshot.contains(&format!(
        r#"strmflow_archive_download_bytes_total{{format="tar"}} {}"#,
        expected_tar_bytes
    )));

    assert!(snapshot.contains(r#"strmflow_archive_downloads_active{format="zip"} 0"#));
    assert!(snapshot.contains(
        r#"strmflow_archive_downloads_total{format="zip",mode="full",outcome="client_aborted"} 1"#
    ));
    assert!(snapshot.contains(
        r#"strmflow_archive_download_duration_seconds_count{format="zip",mode="full",outcome="client_aborted"} 1"#
    ));
}

#[test]
fn test_updater_label_normalizers() {
    assert_eq!(updater_channel_label("stable"), "stable");
    assert_eq!(updater_channel_label("dev"), "dev");
    assert_eq!(updater_channel_label(" DEV "), "dev");
    assert_eq!(updater_channel_label("v0.9.9"), "stable");
    assert_eq!(updater_channel_label(""), "stable");

    assert_eq!(
        UpdateCapability::DockerSocket.as_metric_label(),
        "docker_socket"
    );
    assert_eq!(
        UpdateCapability::WatchtowerApi.as_metric_label(),
        "watchtower_api"
    );
    assert_eq!(
        UpdateCapability::DockerManual.as_metric_label(),
        "docker_manual"
    );
    assert_eq!(
        UpdateCapability::NativeBinary.as_metric_label(),
        "native_binary"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_updater_and_archive_metrics_prometheus_snapshot() {
    let handle = install_prometheus_recorder().expect("install prometheus recorder");

    let initial_snapshot = handle.render();
    assert!(initial_snapshot.contains("# HELP strmflow_updater_restart_lease_expirations_total "));
    assert!(initial_snapshot
        .contains("# TYPE strmflow_updater_restart_lease_expirations_total counter"));
    assert!(initial_snapshot.contains("strmflow_updater_restart_lease_expirations_total 0"));

    assert_updater_metrics(&handle);
    assert_raii_archive_guard_cleanup(&handle);
    assert_streaming_archive_telemetry(&handle).await;
}
