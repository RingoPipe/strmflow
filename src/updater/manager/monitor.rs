use super::super::docker;
use super::lock::ApplyLockState;
use super::UpdateManager;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const DEFAULT_HELPER_POLL_INTERVAL: Duration = Duration::from_secs(2);

impl UpdateManager {
    pub(super) fn spawn_helper_exit_monitor(&self, helper_id: String, expires_at: Instant) {
        let apply_state = Arc::clone(&self.apply_state);
        let last_error = Arc::clone(&self.last_error);
        let socket_path = self.docker_socket_path.clone();
        let poll_interval = self.helper_poll_interval.max(Duration::from_millis(10));
        #[cfg(test)]
        let test_clock_offset = Arc::clone(&self.test_clock_offset);
        let mut shutdown_rx = self.current_shutdown_rx();

        tokio::spawn(async move {
            let before_expiry = || {
                #[cfg(test)]
                {
                    Self::now_with_offset(&test_clock_offset) < expires_at
                }
                #[cfg(not(test))]
                {
                    Instant::now() < expires_at
                }
            };
            while before_expiry() {
                if shutdown_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
                    return;
                }
                if let Some(rx) = shutdown_rx.as_mut() {
                    tokio::select! {
                        biased;
                        res = rx.changed() => {
                            if res.is_err() || *rx.borrow() {
                                return;
                            }
                            continue;
                        }
                        () = tokio::time::sleep(poll_interval) => {}
                    }
                } else {
                    tokio::time::sleep(poll_interval).await;
                }
                if *apply_state.lock() != (ApplyLockState::RestartPending { expires_at }) {
                    return;
                }
                if let Some(exit_code) =
                    docker::inspect_helper_container_exited(&socket_path, &helper_id).await
                {
                    let cleared = {
                        let mut state = apply_state.lock();
                        if *state == (ApplyLockState::RestartPending { expires_at }) {
                            *state = ApplyLockState::Idle;
                            true
                        } else {
                            false
                        }
                    };
                    if cleared {
                        tracing::warn!(
                            helper_id = %helper_id,
                            exit_code = ?exit_code,
                            "Docker self-update helper exited while container stayed running; releasing update lock"
                        );
                        if let Some(code) = exit_code.filter(|&c| c != 0) {
                            *last_error.write() = Some(format!(
                                "自更新辅助容器异常退出 (exit code {})，已自动解除更新锁定",
                                code
                            ));
                        }
                    }
                    return;
                }
            }
        });
    }
}
