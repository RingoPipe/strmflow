use crate::engine::SyncCoordinator;
use std::path::PathBuf;

impl SyncCoordinator {
    #[allow(dead_code)]
    pub async fn flush_and_close_log_writer(&self) {
        self.log_writer.flush_and_close().await;
    }

    async fn validate_log_dir_async(
        &self,
        log_dir: PathBuf,
        op_name: &'static str,
    ) -> Option<PathBuf> {
        let raw = log_dir.to_string_lossy().into_owned();
        let coord = self.clone();
        let raw_bg = raw.clone();
        let validated =
            match tokio::task::spawn_blocking(move || coord.validate_log_dir_for_self(&raw_bg))
                .await
            {
                Ok(res) => res,
                Err(err) => {
                    tracing::warn!(
                        operation = op_name,
                        log_dir = %raw,
                        error = %err,
                        "Skipping log maintenance because log_dir validation task failed"
                    );
                    return None;
                }
            };
        match validated {
            Ok(validated_dir) => Some(validated_dir),
            Err(err) => {
                tracing::warn!(
                    operation = op_name,
                    log_dir = %raw,
                    error = %err,
                    "Skipping log maintenance because logging.log_dir failed confinement validation"
                );
                None
            }
        }
    }

    pub async fn clear_file_logs(&self, log_dir: PathBuf) -> usize {
        let Some(validated_dir) = self
            .validate_log_dir_async(log_dir, "clear_file_logs")
            .await
        else {
            return 0;
        };
        self.log_writer.clear_files(validated_dir).await
    }

    pub async fn cleanup_expired_logs(&self, log_dir: PathBuf, retention_days: u64) -> usize {
        let Some(validated_dir) = self
            .validate_log_dir_async(log_dir, "cleanup_expired_logs")
            .await
        else {
            return 0;
        };
        self.log_writer
            .cleanup_expired(validated_dir, retention_days)
            .await
    }

    pub async fn shutdown_log_writer(&self) {
        self.log_writer.shutdown().await;
    }

    pub async fn shutdown_log_writer_with_timeout(&self, timeout: std::time::Duration) -> bool {
        self.log_writer.shutdown_with_timeout(timeout).await
    }
}
