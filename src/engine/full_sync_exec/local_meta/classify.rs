use super::super::state::{FullSyncRules, LocalOnlyMetaItem};
use crate::job_control::JobControl;
use crate::metadata::{
    evaluate_alive_metadata, is_stream_tech_cache, AliveMetaDecision, AliveMetaInput,
};
use crate::models::SyncTask;
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) struct ClassifiedLocalOnlyMetas {
    pub(super) local_metas_to_delete: Vec<(PathBuf, String)>,
    pub(super) upload_candidates: Vec<(LocalOnlyMetaItem, String)>,
    pub(super) cancelled: bool,
}

pub(super) async fn classify_local_only_metadata(
    task: &SyncTask,
    rules: &FullSyncRules,
    has_drive_and_acc: bool,
    task_ctrl: &Arc<JobControl>,
    local_only_metas: Vec<LocalOnlyMetaItem>,
) -> Result<ClassifiedLocalOnlyMetas> {
    let (existing_local_only_metas, cancelled) = if local_only_metas.is_empty() {
        (Vec::new(), task_ctrl.is_cancelled())
    } else {
        let ctrl_bg = Arc::clone(task_ctrl);
        tokio::task::spawn_blocking(move || {
            let mut existing = Vec::with_capacity(local_only_metas.len());
            let mut cancelled = false;
            for item in local_only_metas {
                if ctrl_bg.is_cancelled() {
                    cancelled = true;
                    break;
                }
                if item.local_path.exists() {
                    existing.push(item);
                }
            }
            (existing, cancelled)
        })
        .await
        .map_err(|e| anyhow!("检查本地多余元数据状态任务异常: {e}"))?
    };
    if cancelled {
        return Ok(ClassifiedLocalOnlyMetas {
            local_metas_to_delete: Vec::new(),
            upload_candidates: Vec::new(),
            cancelled: true,
        });
    }

    let mut local_metas_to_delete: Vec<(PathBuf, String)> = Vec::new();
    let mut upload_candidates: Vec<(LocalOnlyMetaItem, String)> = Vec::new();
    for item in existing_local_only_metas {
        if task_ctrl.is_cancelled() {
            return Ok(ClassifiedLocalOnlyMetas {
                local_metas_to_delete: Vec::new(),
                upload_candidates: Vec::new(),
                cancelled: true,
            });
        }
        let can_upload =
            rules.upload_exts.contains(&item.ext) && !is_stream_tech_cache(&item.rel_path);
        let dec = evaluate_alive_metadata(
            task,
            AliveMetaInput {
                cloud_exists: false,
                local_exists: true,
                same_content: false,
                cloud_mtime: 0,
                local_mtime: 0,
                cloud_explicitly_deleted_event: false,
                allowed_for_upload: can_upload,
            },
        );
        match dec {
            AliveMetaDecision::DeleteLocal => {
                local_metas_to_delete.push((item.local_path, item.rel_path));
            }
            AliveMetaDecision::UploadNewToCloud => {
                if !has_drive_and_acc {
                    continue;
                }
                let parent_rel = Path::new(&item.rel_path)
                    .parent()
                    .map_or_default(|p| p.to_string_lossy().replace('\\', "/"));
                let full_parent_cp = if parent_rel.is_empty() {
                    item.cloud_path.clone()
                } else {
                    format!("{}/{}", item.cloud_path.trim_end_matches('/'), parent_rel)
                };
                upload_candidates.push((item, full_parent_cp));
            }
            _ => {}
        }
    }

    Ok(ClassifiedLocalOnlyMetas {
        local_metas_to_delete,
        upload_candidates,
        cancelled: false,
    })
}
