use crate::updater::docker::socket::docker_request;
use std::time::Duration;

pub(super) async fn wait_shutdown_signal(
    shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
) {
    match shutdown_rx.as_mut() {
        Some(rx) => {
            if *rx.borrow() {
                return;
            }
            loop {
                if rx.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
                if *rx.borrow() {
                    return;
                }
            }
        }
        None => std::future::pending::<()>().await,
    }
}

pub(super) struct UnstartedHelperGuard {
    socket_path: String,
    helper_id: String,
    armed: bool,
}

impl UnstartedHelperGuard {
    pub(super) fn new(socket_path: &str, helper_id: String) -> Self {
        Self {
            socket_path: socket_path.to_string(),
            helper_id,
            armed: true,
        }
    }

    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for UnstartedHelperGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let socket_path = std::mem::take(&mut self.socket_path);
        let helper_id = std::mem::take(&mut self.helper_id);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let encoded = percent_encoding::utf8_percent_encode(
                    &helper_id,
                    percent_encoding::NON_ALPHANUMERIC,
                );
                let _ = docker_request(
                    &socket_path,
                    "DELETE",
                    &format!("/containers/{}?force=true", encoded),
                    None,
                    Duration::from_secs(10),
                )
                .await;
            });
        }
    }
}

pub(super) async fn force_delete_helper_container(socket_path: &str, helper_id: &str) {
    let _ = docker_request(
        socket_path,
        "DELETE",
        &format!("/containers/{}?force=true", helper_id),
        None,
        Duration::from_secs(10),
    )
    .await;
}
