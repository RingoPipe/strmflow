use crate::api::{bad_request_err, err_resp, fm_err, internal_err, ApiState};
use crate::filemanager;
use crate::models::{CloudStatusRule, SyncTask};
use axum::{http::StatusCode, Json};
use std::path::Path;

pub(super) fn normalize_task_mount_paths(task: &mut SyncTask) {
    task.local_mount_root = task.local_mount_root.trim().to_string();
    task.mount_check_group_id = task.mount_check_group_id.trim().to_string();
    for mapping in &mut task.folder_mappings {
        mapping.local_mount_path = mapping.local_mount_path.trim().to_string();
    }
}

pub(super) fn validate_task_mount_check_group_against_rules(
    mount_checks: &[CloudStatusRule],
    task: &SyncTask,
) -> Result<(), String> {
    let group_id = task.mount_check_group_id.trim();
    if group_id.is_empty() {
        return Ok(());
    }
    let exists = mount_checks.iter().any(|rule| rule.id.trim() == group_id);
    if !exists {
        return Err(format!(
            "掉盘检测规则 '{}' 不存在或已被删除，请重新选择有效的检测组或改为不启用",
            group_id
        ));
    }
    Ok(())
}

pub(super) fn validate_task_mount_check_group(
    st: &ApiState,
    task: &SyncTask,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if task.mount_check_group_id.trim().is_empty() {
        return Ok(());
    }
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    validate_task_mount_check_group_against_rules(&cfg.mount_checks, task).map_err(bad_request_err)
}

pub(super) async fn upsert_task_checked(
    st: &ApiState,
    task: &SyncTask,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let task_for_db = task.clone();
    let check_outcome = st
        .coord
        .db
        .run_blocking_write(move |db| -> anyhow::Result<Result<(), String>> {
            if !task_for_db.mount_check_group_id.trim().is_empty() {
                let live_cfg = db.load_config()?;
                if let Err(msg) = validate_task_mount_check_group_against_rules(
                    &live_cfg.mount_checks,
                    &task_for_db,
                ) {
                    return Ok(Err(msg));
                }
            }
            db.upsert_task(&task_for_db)?;
            Ok(Ok(()))
        })
        .await
        .map_err(internal_err)?;
    check_outcome.map_err(bad_request_err)
}

pub(super) async fn validate_task_local_roots(
    st: &ApiState,
    task: &SyncTask,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let mut paths_to_validate: Vec<(String, String)> = Vec::new();
    if !task.strm_output_dir.trim().is_empty() {
        paths_to_validate.push(("strm_output_dir".to_string(), task.strm_output_dir.clone()));
    }
    if !task.local_mount_root.trim().is_empty() {
        paths_to_validate.push((
            "local_mount_root".to_string(),
            task.local_mount_root.clone(),
        ));
    }
    for (idx, m) in task.folder_mappings.iter().enumerate() {
        let sub = m.strm_sub_dir.trim();
        if !sub.is_empty()
            && (Path::new(sub).is_absolute() || Path::new(sub).has_root() || sub.contains(':'))
        {
            paths_to_validate.push((
                format!("folder_mappings[{}].strm_sub_dir", idx),
                sub.to_string(),
            ));
        }
        let mount_path = m.local_mount_path.trim();
        if !mount_path.is_empty() {
            paths_to_validate.push((
                format!("folder_mappings[{}].local_mount_path", idx),
                mount_path.to_string(),
            ));
        }
    }
    if paths_to_validate.is_empty() {
        return Ok(());
    }

    let sem = std::sync::Arc::clone(&st.blocking_fs_semaphore);
    let coord_bg = st.coord.clone();
    let validation_res = tokio::time::timeout(std::time::Duration::from_secs(12), async move {
        let fs_permit = sem
            .acquire_owned()
            .await
            .map_err(|_| err_resp(StatusCode::SERVICE_UNAVAILABLE, "文件系统并发队列已关闭"))?;
        match tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let _permit = fs_permit;
            for (field, path) in &paths_to_validate {
                filemanager::validate_configured_local_root(&coord_bg, path, false)
                    .map_err(|err| anyhow::anyhow!("{} ({})", err, field))?;
            }
            Ok(())
        })
        .await
        {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(fm_err(e)),
            Err(join_err) => Err(internal_err(anyhow::anyhow!(
                "任务目录校验任务异常: {}",
                join_err
            ))),
        }
    })
    .await;

    match validation_res {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(err),
        Err(_) => Err(err_resp(
            StatusCode::BAD_REQUEST,
            "任务目录校验超时（12s，疑似挂载卡死）",
        )),
    }
}
