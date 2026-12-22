use super::validation::{validate_gd_webhook_token, GdWebhookInput, WebhookOutcome};
use crate::api::drives::DebounceWorkerGuard;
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
                _ = sleep => {}
                _ = shutdown_rx.wait_for(|&shutting_down| shutting_down) => {
                    break;
                }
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
    if *st.shutdown_rx.borrow() {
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

    let Ok(Some(drive)) = st.coord.db.find_drive_by_channel(&input.channel_id).await else {
        // Silently ignore unknown/expired channels without flooding logs.
        return WebhookOutcome::NoContent;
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

    let did = drive.drive_id.clone();
    let should_spawn = enqueue_gd_webhook_debounce(st, &did);
    st.coord.emit_log(
        "DEBUG",
        "GDWebhook",
        format!(
            "收到网盘 '{}' Webhook 推送 (state={}, 队列状态={})",
            drive.drive_name,
            input.resource_state,
            if should_spawn {
                "启动防抖"
            } else {
                "延长防抖窗口"
            }
        ),
    );

    if should_spawn {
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
