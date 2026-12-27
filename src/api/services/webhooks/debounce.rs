use super::validation::{validate_gd_webhook_token, GdWebhookInput, WebhookOutcome};
use crate::api::drives::{clamp_log_field, DebounceWorkerGuard, WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS};
use crate::api::{ApiState, DriveDebounceState};
use crate::models::ServerConfig;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

fn enqueue_gd_webhook_debounce(st: &ApiState, drive_id: &str) -> bool {
    let now = Instant::now();
    let mut map = st.webhook_debouncer.lock();
    if let Some(entry) = map.get_mut(drive_id) {
        entry.last_seen = now;
        entry.dirty = true;
        if entry.worker_active {
            false
        } else {
            entry.first_seen = now;
            entry.worker_active = true;
            true
        }
    } else {
        map.insert(
            drive_id.to_string(),
            DriveDebounceState {
                first_seen: now,
                last_seen: now,
                dirty: true,
                worker_active: true,
            },
        );
        true
    }
}

fn load_debounce_idle_secs(st: &ApiState, drive_id: &str) -> u64 {
    match st.coord.db.load_config() {
        Ok(cfg_now) => cfg_now.server.debounce_seconds.max(1),
        Err(err) => {
            tracing::error!(
                component = "webhook",
                kind = "load_config",
                drive_id = %drive_id,
                error = %err,
                "Webhook worker failed to load config; falling back to default debounce settings"
            );
            crate::metrics::record_background_error("webhook", "load_config");
            st.coord.emit_log(
                "ERROR",
                "GDWebhook",
                format!(
                    "Webhook 防抖器加载配置失败 ({})，将使用默认防抖参数: {}",
                    drive_id, err
                ),
            );
            ServerConfig::default().debounce_seconds.max(1)
        }
    }
}

async fn run_gd_webhook_debounce_loop(
    st_clone: ApiState,
    did: String,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    mut guard: DebounceWorkerGuard,
) {
    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        let idle_secs = load_debounce_idle_secs(&st_clone, &did);
        let idle_target = Duration::from_secs(idle_secs);
        let max_wait = Duration::from_secs(idle_secs.saturating_mul(3).clamp(30, 180));

        let (sleep_dur, should_run) = {
            let mut map = st_clone.webhook_debouncer.lock();
            let Some(entry) = map.get_mut(&did) else {
                guard.disarm();
                break;
            };
            let idle_elapsed = entry.last_seen.elapsed();
            let total_elapsed = entry.first_seen.elapsed();
            if idle_elapsed >= idle_target || total_elapsed >= max_wait {
                entry.dirty = false;
                (Duration::ZERO, true)
            } else {
                let rem_idle = idle_target.saturating_sub(idle_elapsed);
                let rem_max = max_wait.saturating_sub(total_elapsed);
                (rem_idle.min(rem_max), false)
            }
        };

        if !should_run {
            let sleep = tokio::time::sleep(sleep_dur.max(Duration::from_millis(100)));
            tokio::select! {
                biased;
                _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                    break;
                }
                _ = sleep => {}
            }
            continue;
        }

        if *shutdown_rx.borrow() {
            break;
        }

        let shutdown_ctrl = st_clone.coord.shutdown_linked_control();
        if let Err(e) = st_clone
            .coord
            .run_drive_incremental_sync_with_control(
                &did,
                "RealtimeWebhook",
                false,
                Some(shutdown_ctrl.control()),
            )
            .await
        {
            if !shutdown_ctrl.control().is_cancelled() {
                st_clone.coord.emit_log(
                    "ERROR",
                    "GDWebhook",
                    format!("实时增量同步异常 ({}): {}", did, e),
                );
            }
        }

        if *shutdown_rx.borrow() {
            break;
        }

        let mut map = st_clone.webhook_debouncer.lock();
        if let Some(entry) = map.get_mut(&did) {
            if entry.dirty {
                entry.first_seen = Instant::now();
                continue;
            }
        }
        map.remove(&did);
        guard.disarm();
        break;
    }
}

pub(in crate::api) async fn handle_gd_webhook_service(
    st: &ApiState,
    input: GdWebhookInput<'_>,
) -> WebhookOutcome {
    if st.is_shutting_down() {
        return WebhookOutcome::ServiceUnavailable;
    }
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Google Drive webhook failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return WebhookOutcome::ServiceUnavailable;
        }
    };
    let expected_secret = cfg.server.gd_webhook_secret.trim();
    if !validate_gd_webhook_token(st, expected_secret, &input) {
        return WebhookOutcome::Forbidden;
    }

    let drive = match st.coord.db.find_drive_by_channel(&input.channel_id).await {
        Ok(Some(drive)) => drive,
        Ok(None) => {
            // Silently ignore unknown/expired channels without flooding logs.
            return WebhookOutcome::NoContent;
        }
        Err(err) => {
            tracing::error!(
                error = %err,
                "Google Drive webhook failed to look up channel in database"
            );
            return WebhookOutcome::ServiceUnavailable;
        }
    };

    if input.resource_state == "sync" {
        st.coord.emit_log(
            "INFO",
            "GDWebhook",
            format!(
                "收到网盘 '{}' Google Push 握手确认信号 (channel={})",
                drive.drive_name, input.channel_id
            ),
        );
        return WebhookOutcome::Ok;
    }

    if st.is_shutting_down() {
        return WebhookOutcome::ServiceUnavailable;
    }

    let did = drive.drive_id.clone();
    let should_spawn = enqueue_gd_webhook_debounce(st, &did);
    let clamped_state = clamp_log_field(input.resource_state, WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS);
    st.coord.emit_log(
        "DEBUG",
        "GDWebhook",
        format!(
            "收到网盘 '{}' Webhook 推送 (state={}, 队列状态={})",
            drive.drive_name,
            clamped_state,
            if should_spawn {
                "启动防抖"
            } else {
                "延长防抖窗口"
            }
        ),
    );

    if should_spawn {
        if st.is_shutting_down() {
            st.webhook_debouncer.lock().remove(&did);
            return WebhookOutcome::ServiceUnavailable;
        }
        let st_clone = st.clone();
        let shutdown_rx = st.shutdown_rx.clone();
        let guard = DebounceWorkerGuard::new(Arc::clone(&st.webhook_debouncer), did.clone());
        let mut tasks = st.webhook_tasks.lock();
        crate::metrics::reap_join_set_finished(&mut tasks, "webhook", Some(&st.coord));
        tasks.spawn(run_gd_webhook_debounce_loop(
            st_clone,
            did,
            shutdown_rx,
            guard,
        ));
    }
    WebhookOutcome::Ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{
        LoginRateLimiter, MetricsRuntimeOverrides, WebhookGraceState, ARCHIVE_DOWNLOAD_CONCURRENCY,
        BLOCKING_FS_CONCURRENCY, LOGIN_VERIFY_CONCURRENCY, SYNC_ALL_INCREMENTAL_CONCURRENCY,
        WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
    };
    use crate::db::{Database, DriveMetadataUpsert};
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{AppConfig, CloudProviderType};
    use parking_lot::Mutex;
    use std::collections::HashMap;

    async fn test_state_with_channel(
        tmp: &tempfile::TempDir,
        secret: &str,
    ) -> (ApiState, tokio::sync::watch::Sender<bool>) {
        let db = Database::open(&tmp.path().join("wh_debounce.db")).unwrap();
        let mut cfg = AppConfig::default();
        cfg.server.gd_webhook_secret = secret.into();
        db.save_config(&cfg).await.unwrap();
        db.upsert_drive_metadata(DriveMetadataUpsert {
            drive_id: "td-1".into(),
            account_id: "acc-1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            provider_type: CloudProviderType::GoogleDrive,
            provider_config_json: "{}".into(),
        })
        .await
        .unwrap();
        db.update_drive_watch_channel("td-1", "ch-known", "res-1", Some(4_102_444_800_000))
            .await
            .unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let st = ApiState {
            coord,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install test prometheus recorder"),
            metrics_overrides: MetricsRuntimeOverrides::default(),
            import_root: tmp.path().to_path_buf(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
                ARCHIVE_DOWNLOAD_CONCURRENCY,
            )),
            shutdown_rx,
        };
        (st, shutdown_tx)
    }

    #[tokio::test]
    async fn enqueue_gd_webhook_debounce_tracks_worker_active_and_dirty_transitions() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (st, _tx) = test_state_with_channel(&tmp, "sec-1").await;

        assert!(enqueue_gd_webhook_debounce(&st, "td-1"));
        assert!(!enqueue_gd_webhook_debounce(&st, "td-1"));

        {
            let mut map = st.webhook_debouncer.lock();
            let entry = map.get_mut("td-1").unwrap();
            assert!(entry.dirty);
            assert!(entry.worker_active);
            entry.worker_active = false;
            entry.dirty = false;
        }

        // Inactive entry should respawn a worker and mark dirty again.
        assert!(enqueue_gd_webhook_debounce(&st, "td-1"));
        {
            let map = st.webhook_debouncer.lock();
            let entry = map.get("td-1").unwrap();
            assert!(entry.dirty);
            assert!(entry.worker_active);
        }

        st.coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn handle_gd_webhook_service_handles_forbidden_unknown_sync_and_shutdown() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (st, shutdown_tx) = test_state_with_channel(&tmp, "sec-1").await;

        let forbidden = handle_gd_webhook_service(
            &st,
            GdWebhookInput {
                resource_state: "change",
                channel_id: "ch-known".into(),
                channel_token: "wrong",
            },
        )
        .await;
        assert_eq!(forbidden, WebhookOutcome::Forbidden);

        let unknown = handle_gd_webhook_service(
            &st,
            GdWebhookInput {
                resource_state: "change",
                channel_id: "ch-unknown".into(),
                channel_token: "sec-1",
            },
        )
        .await;
        assert_eq!(unknown, WebhookOutcome::NoContent);

        let sync_ack = handle_gd_webhook_service(
            &st,
            GdWebhookInput {
                resource_state: "sync",
                channel_id: "ch-known".into(),
                channel_token: "sec-1",
            },
        )
        .await;
        assert_eq!(sync_ack, WebhookOutcome::Ok);
        assert!(st.webhook_debouncer.lock().is_empty());

        shutdown_tx.send(true).unwrap();
        let shutting_down = handle_gd_webhook_service(
            &st,
            GdWebhookInput {
                resource_state: "change",
                channel_id: "ch-known".into(),
                channel_token: "sec-1",
            },
        )
        .await;
        assert_eq!(shutting_down, WebhookOutcome::ServiceUnavailable);

        st.coord.shutdown_log_writer().await;
    }
}
