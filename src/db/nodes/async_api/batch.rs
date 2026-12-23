use super::super::IncrementalCommitSideEffects;
use crate::db::{CloudTransferDbBatch, Database};
use crate::models::CloudNode;
use anyhow::Result;
use std::collections::HashMap;

#[allow(dead_code)]
impl Database {
    pub async fn upsert_nodes_batch(&self, nodes: &[CloudNode]) -> Result<()> {
        if nodes.is_empty() {
            return Ok(());
        }
        let nodes = nodes.to_vec();
        self.run_blocking_write(move |db| db.upsert_nodes_batch(&nodes))
            .await
    }

    pub async fn update_nodes_name_and_resolve_paths_batch(
        &self,
        updates: &[(String, String)],
    ) -> Result<HashMap<String, Option<String>>> {
        if updates.is_empty() {
            return Ok(HashMap::new());
        }
        let updates = updates.to_vec();
        self.run_blocking_write(move |db| db.update_nodes_name_and_resolve_paths_batch(&updates))
            .await
    }

    pub async fn update_nodes_parent_and_resolve_paths_batch(
        &self,
        updates: &[(String, String)],
    ) -> Result<HashMap<String, Option<String>>> {
        if updates.is_empty() {
            return Ok(HashMap::new());
        }
        let updates = updates.to_vec();
        self.run_blocking_write(move |db| db.update_nodes_parent_and_resolve_paths_batch(&updates))
            .await
    }

    #[allow(dead_code)]
    pub async fn commit_incremental_batch(
        &self,
        drive_id: &str,
        upserts: &[CloudNode],
        deleted_dir_ids: &[String],
        deleted_file_ids: &[String],
        new_token: Option<&str>,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let upserts = upserts.to_vec();
        let deleted_dir_ids = deleted_dir_ids.to_vec();
        let deleted_file_ids = deleted_file_ids.to_vec();
        let new_token = new_token.map(str::to_string);
        self.run_blocking_write(move |db| {
            db.commit_incremental_batch(
                &drive_id,
                &upserts,
                &deleted_dir_ids,
                &deleted_file_ids,
                new_token.as_deref(),
                &IncrementalCommitSideEffects::default(),
            )
        })
        .await
    }

    pub async fn commit_cloud_transfer_batch(
        &self,
        batch: CloudTransferDbBatch,
    ) -> Result<HashMap<String, Option<String>>> {
        if batch.is_empty() {
            return Ok(HashMap::new());
        }
        self.run_blocking_write(move |db| db.commit_cloud_transfer_batch(&batch))
            .await
    }
}
