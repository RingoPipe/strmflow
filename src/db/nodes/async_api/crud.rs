use crate::db::Database;
use crate::models::CloudNode;
use anyhow::Result;

#[allow(dead_code)]
impl Database {
    pub async fn get_node(&self, id: &str) -> Result<Option<CloudNode>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_node(&id)).await
    }

    pub async fn resolve_node_path(&self, id: &str) -> Result<Option<String>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.resolve_node_path(&id)).await
    }

    pub async fn upsert_node(&self, n: &CloudNode) -> Result<()> {
        let n = n.clone();
        self.run_blocking_write(move |db| db.upsert_node(&n)).await
    }

    pub async fn delete_node_subtree(&self, folder_id: &str) -> Result<usize> {
        let folder_id = folder_id.to_string();
        self.run_blocking_write(move |db| db.delete_node_subtree(&folder_id))
            .await
    }

    pub async fn delete_single_node(&self, file_id: &str) -> Result<()> {
        let file_id = file_id.to_string();
        self.run_blocking_write(move |db| db.delete_single_node(&file_id))
            .await
    }

    pub async fn update_node_parent(&self, file_id: &str, new_parent_id: &str) -> Result<()> {
        let file_id = file_id.to_string();
        let new_parent_id = new_parent_id.to_string();
        self.run_blocking_write(move |db| db.update_node_parent(&file_id, &new_parent_id))
            .await
    }

    pub async fn update_node_name(&self, file_id: &str, new_name: &str) -> Result<()> {
        let file_id = file_id.to_string();
        let new_name = new_name.to_string();
        self.run_blocking_write(move |db| db.update_node_name(&file_id, &new_name))
            .await
    }

    pub async fn refresh_drive_node_count(&self, drive_id: &str) -> Result<()> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| db.refresh_drive_node_count(&drive_id))
            .await
    }

    pub async fn list_all_drive_nodes(&self, drive_id: &str) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| db.list_all_drive_nodes(&drive_id))
            .await
    }

    pub async fn list_drive_nodes_for_scope<S: AsRef<str>>(
        &self,
        drive_id: &str,
        rel_segments: &[S],
    ) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let owned: Vec<String> = rel_segments
            .iter()
            .map(|s| s.as_ref().to_string())
            .collect();
        self.run_blocking(move |db| {
            let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
            db.list_drive_nodes_for_scope(&drive_id, &refs)
        })
        .await
    }

    pub async fn refresh_drive_stats_and_token(
        &self,
        drive_id: &str,
        new_token: &str,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let new_token = new_token.to_string();
        self.run_blocking_write(move |db| db.refresh_drive_stats_and_token(&drive_id, &new_token))
            .await
    }
}
