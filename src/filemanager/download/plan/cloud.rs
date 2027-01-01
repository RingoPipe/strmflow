use super::super::helpers::{deduplicate_entry_path, sanitize_entry_rel_path};
use super::super::{ArchiveSourceEntry, MAX_ARCHIVE_FILES, MAX_ARCHIVE_FOLDERS};
use crate::db::BlockingReadDb;
use crate::engine::SyncCoordinator;
use crate::filemanager::{ensure_cloud_node_belongs_to_drive, validate_cloud_id};
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::{anyhow, bail, Result};
use std::collections::{HashSet, VecDeque};

pub(super) type CloudArchiveCollection = (
    DriveRecord,
    GoogleAccount,
    Vec<ArchiveSourceEntry>,
    u64,
    String,
);

#[derive(Default)]
struct CloudArchiveCollector {
    out: Vec<ArchiveSourceEntry>,
    used_paths: HashSet<String>,
    sum_bytes: u64,
    visited_folders_total: usize,
}

impl CloudArchiveCollector {
    fn record_visited_folder(&mut self) -> Result<()> {
        if self.visited_folders_total >= MAX_ARCHIVE_FOLDERS {
            bail!("单次打包目录数超过上限（{} 个）", MAX_ARCHIVE_FOLDERS);
        }
        self.visited_folders_total += 1;
        Ok(())
    }

    fn push_file(&mut self, raw_rel_path: &str, node_id: String, raw_size: i64) -> Result<()> {
        if self.out.len() >= MAX_ARCHIVE_FILES {
            bail!("单次打包文件数超过上限（{} 个）", MAX_ARCHIVE_FILES);
        }
        let rel =
            deduplicate_entry_path(sanitize_entry_rel_path(raw_rel_path), &mut self.used_paths);
        let sz = raw_size.max(0) as u64;
        self.sum_bytes = self.sum_bytes.saturating_add(sz);
        self.out.push(ArchiveSourceEntry::Cloud {
            archive_path: rel,
            node_id,
            size: sz,
        });
        Ok(())
    }

    fn collect_folder(
        &mut self,
        db: &BlockingReadDb,
        drive_id: &str,
        root_id: &str,
        root_name: &str,
    ) -> Result<()> {
        let mut queue: VecDeque<(String, String)> = VecDeque::new();
        let mut visited_folders: HashSet<String> = HashSet::new();
        self.record_visited_folder()?;
        visited_folders.insert(root_id.to_string());
        queue.push_back((root_id.to_string(), root_name.to_string()));
        while let Some((folder_id, rel_prefix)) = queue.pop_front() {
            let children = db.list_direct_children_alive(drive_id, &folder_id)?;
            for child in children {
                let child_rel = format!("{}/{}", rel_prefix, child.name);
                if child.is_dir {
                    if visited_folders.insert(child.id.clone()) {
                        self.record_visited_folder()?;
                        queue.push_back((child.id, child_rel));
                    }
                } else {
                    self.push_file(&child_rel, child.id, child.size)?;
                }
            }
        }
        Ok(())
    }
}

pub(super) async fn collect_cloud_archive_entries(
    coord: &SyncCoordinator,
    drive_id_q: String,
    item_ids: Vec<String>,
) -> Result<CloudArchiveCollection> {
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;

            let mut collector = CloudArchiveCollector::default();
            let mut first_name = String::new();

            for raw_id in &item_ids {
                let clean_id = validate_cloud_id(raw_id, "云端节点 ID")?;
                let root_node = db
                    .get_node(&clean_id)?
                    .ok_or_else(|| anyhow!("云端节点 '{}' 不存在", clean_id))?;
                ensure_cloud_node_belongs_to_drive(&root_node, &drive.drive_id)?;
                if first_name.is_empty() {
                    first_name = root_node.name.clone();
                }

                if !root_node.is_dir {
                    collector.push_file(&root_node.name, root_node.id, root_node.size)?;
                } else {
                    collector.collect_folder(
                        &db,
                        &drive.drive_id,
                        &root_node.id,
                        &root_node.name,
                    )?;
                }
            }
            Ok((drive, acc, collector.out, collector.sum_bytes, first_name))
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::CloudArchiveCollector;
    use crate::filemanager::download::{ArchiveSourceEntry, MAX_ARCHIVE_FILES};

    #[test]
    fn cloud_archive_collector_clamps_negative_sizes_and_deduplicates_paths() {
        let mut collector = CloudArchiveCollector::default();
        collector
            .push_file("movie.mkv", "n1".to_string(), -50)
            .expect("first file should succeed");
        collector
            .push_file("movie.mkv", "n2".to_string(), 1024)
            .expect("duplicate path should be deduplicated");

        assert_eq!(collector.sum_bytes, 1024);
        assert_eq!(collector.out.len(), 2);
        match (&collector.out[0], &collector.out[1]) {
            (
                ArchiveSourceEntry::Cloud {
                    archive_path: p1,
                    size: s1,
                    ..
                },
                ArchiveSourceEntry::Cloud {
                    archive_path: p2,
                    size: s2,
                    ..
                },
            ) => {
                assert_eq!(p1, "movie.mkv");
                assert_eq!(*s1, 0);
                assert_ne!(p2, "movie.mkv");
                assert_eq!(*s2, 1024);
            }
            other => panic!("unexpected archive entries: {:?}", other),
        }
    }

    #[test]
    fn cloud_archive_collector_enforces_max_file_limit() {
        let mut collector = CloudArchiveCollector::default();
        for idx in 0..MAX_ARCHIVE_FILES {
            collector
                .push_file(&format!("file_{idx}.bin"), format!("n{idx}"), 1)
                .expect("within limit");
        }
        let err = collector
            .push_file("overflow.bin", "overflow".to_string(), 1)
            .expect_err("exceeding MAX_ARCHIVE_FILES should fail");
        assert!(err.to_string().contains("单次打包文件数超过上限"));
    }

    #[test]
    fn cloud_archive_collector_enforces_global_max_folder_limit() {
        use crate::filemanager::download::MAX_ARCHIVE_FOLDERS;

        let mut collector = CloudArchiveCollector::default();
        for _ in 0..MAX_ARCHIVE_FOLDERS {
            collector
                .record_visited_folder()
                .expect("within global folder limit");
        }
        let err = collector
            .record_visited_folder()
            .expect_err("exceeding MAX_ARCHIVE_FOLDERS should fail");
        assert!(err.to_string().contains("单次打包目录数超过上限"));
    }
}
