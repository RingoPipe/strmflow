use crate::db::Database;
use crate::models::CloudNode;
use anyhow::Result;

#[allow(dead_code)]
impl Database {
    pub async fn count_subtree_files(&self, folder_id: &str) -> Result<usize> {
        let folder_id = folder_id.to_string();
        self.run_blocking(move |db| db.count_subtree_files(&folder_id))
            .await
    }

    #[allow(dead_code)]
    pub async fn list_siblings_by_name(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        let name = name.to_string();
        self.run_blocking(move |db| db.list_siblings_by_name(&drive_id, &parent_id, &name))
            .await
    }

    #[allow(dead_code)]
    pub async fn list_direct_children_alive(
        &self,
        drive_id: &str,
        parent_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        self.run_blocking(move |db| db.list_direct_children_alive(&drive_id, &parent_id))
            .await
    }

    #[allow(dead_code)]
    pub async fn find_surviving_sibling(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        excluded_id: &str,
    ) -> Result<Option<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        let name = name.to_string();
        let excluded_id = excluded_id.to_string();
        self.run_blocking(move |db| {
            db.find_surviving_sibling(&drive_id, &parent_id, &name, &excluded_id)
        })
        .await
    }

    pub async fn list_subtree_files_with_rel_path(
        &self,
        drive_id: &str,
        root_folder_id: &str,
    ) -> Result<Vec<(CloudNode, String)>> {
        let drive_id = drive_id.to_string();
        let root_folder_id = root_folder_id.to_string();
        self.run_blocking(move |db| db.list_subtree_files_with_rel_path(&drive_id, &root_folder_id))
            .await
    }

    pub async fn find_folder_id_by_path(
        &self,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        let drive_id = drive_id.to_string();
        let cloud_path = cloud_path.to_string();
        self.run_blocking(move |db| db.find_folder_id_by_path(&drive_id, &cloud_path))
            .await
    }

    pub async fn browse_children(&self, drive_id: &str, parent_id: &str) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        self.run_blocking(move |db| db.browse_children(&drive_id, &parent_id))
            .await
    }

    pub async fn replace_folder_direct_children(
        &self,
        drive_id: &str,
        parent_id: &str,
        live_children: &[CloudNode],
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        let live_children = live_children.to_vec();
        self.run_blocking_write(move |db| {
            db.replace_folder_direct_children(&drive_id, &parent_id, &live_children)
        })
        .await
    }
}
