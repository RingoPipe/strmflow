use super::super::{fm_service_err, internal_service_err, ServiceError};
use crate::api::ApiState;
use crate::filemanager;
use crate::models::AppConfig;
use std::path::{Path, PathBuf};

pub(super) fn collect_mount_sign_files_to_probe(
    st: &ApiState,
    cfg: &AppConfig,
    existing: &AppConfig,
) -> Result<(filemanager::MountSignFilePolicy, Vec<String>), ServiceError> {
    let mount_policy = filemanager::MountSignFilePolicy::from_coordinator(&st.coord);
    let mut mount_sign_files_to_probe: Vec<String> = Vec::new();
    for rule in &cfg.mount_checks {
        let sign_file = rule.sign_file.trim();
        if sign_file.is_empty() {
            continue;
        }
        filemanager::validate_mount_sign_file_lexical(&mount_policy, sign_file)
            .map_err(fm_service_err)?;
        if !rule.enabled {
            continue;
        }
        let unchanged_enabled = existing
            .mount_checks
            .iter()
            .any(|prev| prev.enabled && prev.sign_file.trim() == sign_file);
        if !unchanged_enabled && !mount_sign_files_to_probe.iter().any(|p| p == sign_file) {
            mount_sign_files_to_probe.push(sign_file.to_string());
        }
    }
    Ok((mount_policy, mount_sign_files_to_probe))
}

pub(super) async fn validate_config_blocking_fs_paths(
    st: &ApiState,
    cfg: &AppConfig,
    existing: &AppConfig,
    restore: bool,
    mount_policy: filemanager::MountSignFilePolicy,
    mount_sign_files_to_probe: Vec<String>,
) -> Result<Result<PathBuf, String>, ServiceError> {
    let fm_roots: Vec<String> = if restore {
        cfg.file_manager_roots
            .iter()
            .map(|root| root.path.clone())
            .filter(|path| !path.trim().is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let new_default_strm = cfg
        .strm_defaults
        .default_strm_output_root
        .trim()
        .to_string();
    let unchanged_default_strm =
        new_default_strm == existing.strm_defaults.default_strm_output_root.trim();
    let raw_log_dir = cfg.logging.log_dir.clone();
    let new_log_dir = raw_log_dir.trim().to_string();
    let unchanged_log_dir = new_log_dir == existing.logging.log_dir.trim();

    let needs_blocking_fs = !fm_roots.is_empty()
        || !new_default_strm.is_empty()
        || !new_log_dir.is_empty()
        || !mount_sign_files_to_probe.is_empty();
    if !needs_blocking_fs {
        return Ok(Err(format!(
            "{}日志目录不能为空或包含非法字符",
            filemanager::ACCESS_DENIED_PREFIX
        )));
    }
    if st.is_shutting_down() {
        return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
    }

    let sem = std::sync::Arc::clone(&st.blocking_fs_semaphore);
    let coord_bg = st.coord.clone();
    let shutdown_rx = st.shutdown_rx.clone();
    let validation_res = tokio::time::timeout(std::time::Duration::from_secs(12), async move {
        let fs_permit = sem
            .acquire_owned()
            .await
            .map_err(|_| ServiceError::ServiceUnavailable("文件系统并发队列已关闭".to_string()))?;
        if *shutdown_rx.borrow() || coord_bg.is_shutting_down() {
            return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
        }
        match tokio::task::spawn_blocking(move || -> anyhow::Result<Result<PathBuf, String>> {
            let _permit = fs_permit;
            if *shutdown_rx.borrow() || coord_bg.is_shutting_down() {
                anyhow::bail!(
                    "{}服务正在关闭",
                    filemanager::BLOCKING_FS_UNAVAILABLE_PREFIX
                );
            }
            for root_path in &fm_roots {
                filemanager::validate_configured_local_root(&coord_bg, root_path, false)?;
            }
            if !new_default_strm.is_empty() {
                if !unchanged_default_strm {
                    filemanager::validate_configured_local_root(
                        &coord_bg,
                        &new_default_strm,
                        false,
                    )?;
                } else {
                    let p = Path::new(&new_default_strm);
                    if filemanager::is_protected_system_path(p)
                        || filemanager::is_in_data_dir(&coord_bg, p)
                    {
                        anyhow::bail!(
                            "{}禁止将受保护的系统目录或数据目录 '{}' 设为默认 STRM 输出目录",
                            filemanager::ACCESS_DENIED_PREFIX,
                            new_default_strm
                        );
                    }
                }
            }
            let validated_log = if !new_log_dir.is_empty() {
                if !unchanged_log_dir {
                    Ok(filemanager::validate_log_dir(&coord_bg, &new_log_dir)?)
                } else {
                    let p = Path::new(&new_log_dir);
                    if filemanager::is_direct_symlink(p)
                        || filemanager::is_protected_system_path(p)
                        || filemanager::is_in_data_dir(&coord_bg, p)
                    {
                        anyhow::bail!(
                            "{}禁止将受保护的系统目录、数据目录或符号链接 '{}' 设为日志目录",
                            filemanager::ACCESS_DENIED_PREFIX,
                            new_log_dir
                        );
                    }
                    filemanager::validate_log_dir(&coord_bg, &new_log_dir)
                        .map_err(|e| e.to_string())
                }
            } else {
                filemanager::validate_log_dir(&coord_bg, &raw_log_dir).map_err(|e| e.to_string())
            };
            for sf in &mount_sign_files_to_probe {
                filemanager::validate_mount_sign_file_with_policy(&mount_policy, sf)?;
            }
            Ok(validated_log)
        })
        .await
        {
            Ok(Ok(validated_log)) => Ok(validated_log),
            Ok(Err(e)) => Err(fm_service_err(e)),
            Err(join_err) => Err(internal_service_err(format!(
                "系统路径与挂载标志文件校验任务异常: {}",
                join_err
            ))),
        }
    })
    .await;

    match validation_res {
        Ok(Ok(validated_log)) => Ok(validated_log),
        Ok(Err(err)) => Err(err),
        Err(_) => Err(ServiceError::BadRequest(
            "路径或挂载标志文件校验超时（12s，疑似挂载卡死）".to_string(),
        )),
    }
}
