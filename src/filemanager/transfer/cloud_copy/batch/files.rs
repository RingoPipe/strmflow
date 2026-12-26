use super::super::accounts::filter_cross_drive_copy_accounts;
use super::CopyJob;
use crate::engine::SyncCoordinator;
use crate::filemanager::transfer::cloud::CloudTransferContext;
use crate::filemanager::types::FmOpResult;
use crate::models::{CloudNode, GoogleAccount};
use futures::stream::{self, StreamExt};
use std::collections::HashMap;

type RunnableFileJob = (CloudNode, Option<String>, Vec<GoogleAccount>);

async fn resolve_source_drive_accounts(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    file_jobs: &[CopyJob],
    out: &mut FmOpResult,
) -> HashMap<String, Vec<GoogleAccount>> {
    let mut accts_by_src_drive: HashMap<String, Vec<GoogleAccount>> = HashMap::new();
    for (node, _) in file_jobs {
        if accts_by_src_drive.contains_key(&node.drive_id) {
            continue;
        }
        let filtered = match filter_cross_drive_copy_accounts(
            coord,
            &node.drive_id,
            &ctx.dst_drive.drive_id,
            &ctx.dst_write_pool.accts,
        )
        .await
        {
            Ok(accts) => accts,
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!(
                    "查询源网盘 ({}) 账号权限失败: {}",
                    node.drive_id, e
                ));
                Vec::new()
            }
        };
        accts_by_src_drive.insert(node.drive_id.clone(), filtered);
    }
    accts_by_src_drive
}

fn build_runnable_file_jobs(
    file_jobs: Vec<CopyJob>,
    accts_by_src_drive: &HashMap<String, Vec<GoogleAccount>>,
    out: &mut FmOpResult,
) -> (Vec<RunnableFileJob>, usize) {
    let mut runnable: Vec<RunnableFileJob> = Vec::with_capacity(file_jobs.len());
    let mut max_pool_len = 1usize;
    for (node, old_p) in file_jobs {
        let accts = accts_by_src_drive
            .get(&node.drive_id)
            .cloned()
            .unwrap_or_default();
        if accts.is_empty() {
            out.failed += 1;
            out.errors.push(format!(
                "复制 '{}' 失败: 目标网盘写号池中无可用账号具备源网盘 ({}) 读取权限，无法跨盘复制文件",
                node.name, node.drive_id
            ));
            continue;
        }
        max_pool_len = max_pool_len.max(accts.len());
        runnable.push((node, old_p, accts));
    }
    (runnable, max_pool_len)
}

pub(super) async fn copy_top_level_files_pooled(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    file_jobs: Vec<CopyJob>,
    out: &mut FmOpResult,
) -> Vec<(CloudNode, Option<String>, CloudNode)> {
    if file_jobs.is_empty() {
        return Vec::new();
    }

    let accts_by_src_drive = resolve_source_drive_accounts(coord, ctx, &file_jobs, out).await;
    let (runnable, max_pool_len) = build_runnable_file_jobs(file_jobs, &accts_by_src_drive, out);
    if runnable.is_empty() {
        return Vec::new();
    }

    let max_streams = crate::gdrive::auto_cloud_write_streams(max_pool_len, 0).max(1);
    let concurrency = max_streams.min(runnable.len()).max(1);
    let mut copy_stream = stream::iter(runnable)
        .map(|(node, old_p, accts)| async move {
            match coord
                .gdrive
                .pool()
                .copy_file_pooled(
                    crate::gdrive::PoolCallCtx {
                        candidates: &accts,
                        pool_key: &ctx.dst_write_pool.pool_key,
                        strategy: ctx.dst_write_pool.strategy,
                        cooldown_base_secs: ctx.dst_write_pool.cooldown_secs,
                    },
                    crate::gdrive::CopyFileRequest {
                        drive_id: &ctx.dst_drive.drive_id,
                        file_id: &node.id,
                        dst_parent_id: &ctx.dst_fid,
                        new_name: Some(&node.name),
                    },
                )
                .await
            {
                Ok(copied) => Ok((node, old_p, copied)),
                Err(e) => Err(format!("复制 '{}' 失败: {}", node.name, e)),
            }
        })
        .buffer_unordered(concurrency);

    let mut succeeded = Vec::new();
    while let Some(res) = copy_stream.next().await {
        match res {
            Ok(item) => succeeded.push(item),
            Err(e) => {
                out.failed += 1;
                out.errors.push(e);
            }
        }
    }
    succeeded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::GoogleAuthType;
    use chrono::Utc;

    fn sample_file(id: &str, drive_id: &str, name: &str) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: drive_id.to_string(),
            name: name.to_string(),
            parent_id: "root".to_string(),
            is_dir: false,
            size: 512,
            mime_type: "video/mp4".to_string(),
            md5_checksum: String::new(),
            modified_time: 0,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    fn sample_account(id: &str) -> GoogleAccount {
        GoogleAccount {
            id: id.to_string(),
            name: id.to_string(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        }
    }

    fn empty_op_result() -> FmOpResult {
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        }
    }

    #[test]
    fn build_runnable_file_jobs_filters_missing_accounts_and_tracks_max_pool_len() {
        let mut accts_by_src = HashMap::new();
        accts_by_src.insert(
            "drv-a".to_string(),
            vec![sample_account("a1"), sample_account("a2")],
        );
        accts_by_src.insert("drv-b".to_string(), Vec::new());

        let jobs = vec![
            (sample_file("f1", "drv-a", "ok.mp4"), Some("/ok.mp4".into())),
            (sample_file("f2", "drv-b", "denied.mp4"), None),
            (sample_file("f3", "drv-missing", "missing_key.mp4"), None),
        ];
        let mut out = empty_op_result();
        let (runnable, max_pool_len) = build_runnable_file_jobs(jobs, &accts_by_src, &mut out);

        assert_eq!(runnable.len(), 1);
        assert_eq!(runnable[0].0.id, "f1");
        assert_eq!(max_pool_len, 2);
        assert_eq!(out.failed, 2);
        assert!(out.errors[0].contains("denied.mp4"));
        assert!(out.errors[0].contains("drv-b"));
        assert!(out.errors[1].contains("missing_key.mp4"));
        assert!(out.errors[1].contains("drv-missing"));
    }
}
