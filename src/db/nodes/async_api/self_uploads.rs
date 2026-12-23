use crate::db::Database;
use anyhow::Result;

#[allow(dead_code)]
impl Database {
    pub async fn record_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<()> {
        let file_id = file_id.to_string();
        let md5_checksum = md5_checksum.to_string();
        self.run_blocking_write(move |db| db.record_self_upload(&file_id, &md5_checksum))
            .await
    }

    pub async fn is_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<bool> {
        let file_id = file_id.to_string();
        let md5_checksum = md5_checksum.to_string();
        self.run_blocking(move |db| db.is_self_upload(&file_id, &md5_checksum))
            .await
    }

    pub async fn prune_expired_self_uploads(&self, ttl_secs: i64) -> Result<usize> {
        self.run_blocking_write(move |db| db.prune_expired_self_uploads(ttl_secs))
            .await
    }
}
