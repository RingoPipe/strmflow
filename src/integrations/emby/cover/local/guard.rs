use std::sync::Arc;
use std::time::Duration;

pub(in crate::integrations::emby) async fn read_local_cover_with_guard(
    item_path: String,
    local_roots: Vec<String>,
    prefer_backdrop: bool,
    blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    timeout: Duration,
) -> Option<(Vec<u8>, &'static str)> {
    let deadline = tokio::time::Instant::now() + timeout;
    let permit = match blocking_fs_semaphore {
        Some(sem) => match tokio::time::timeout_at(deadline, sem.acquire_owned()).await {
            Ok(Ok(permit)) => Some(permit),
            Ok(Err(_)) => return None,
            Err(_) => {
                tracing::debug!(
                    "Local cover scan timed out waiting for blocking_fs_semaphore; falling back to remote cover"
                );
                return None;
            }
        },
        None => None,
    };

    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        return None;
    }

    let join = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        super::try_read_local_cover_bytes(&item_path, &local_roots, prefer_backdrop)
    });
    match tokio::time::timeout(remaining, join).await {
        Ok(Ok(res)) => res,
        Ok(Err(_)) => None,
        Err(_) => {
            tracing::debug!("Local cover scan timed out; falling back to remote cover");
            None
        }
    }
}
