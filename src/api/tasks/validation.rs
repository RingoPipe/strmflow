use super::task_internal_err;
use crate::api::{bad_request_err, err_resp, fm_err, ApiState};
use crate::filemanager;
use crate::models::{CloudStatusRule, StrmMode, SyncTask};
use axum::{http::StatusCode, Json};
use std::path::Path;

const MAX_RESOURCE_ID_LEN: usize = 128;
const MAX_TASK_NAME_LEN: usize = 256;
const MAX_CLOUD_FOLDER_ID_LEN: usize = 256;
const MAX_TASK_TEXT_FIELD_LEN: usize = 4096;
const MAX_META_SIZE_MB: u64 = 1_048_576;
const MAX_FOLDER_MAPPINGS: usize = 512;

fn has_control_chars(raw: &str) -> bool {
    raw.contains('\0') || raw.chars().any(char::is_control)
}

fn validate_no_control_chars(field: &str, raw: &str) -> Result<(), String> {
    if has_control_chars(raw) {
        return Err(format!("{} 包含非法控制字符", field));
    }
    Ok(())
}

pub(super) fn validate_resource_id(
    field: &str,
    raw: &str,
) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    validate_resource_id_str(field, raw).map_err(bad_request_err)
}

pub(super) fn validate_resource_id_str(field: &str, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{} 不能为空", field));
    }
    if trimmed.chars().count() > MAX_RESOURCE_ID_LEN {
        return Err(format!(
            "{} 长度不能超过 {} 个字符",
            field, MAX_RESOURCE_ID_LEN
        ));
    }
    validate_no_control_chars(field, trimmed)?;
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return Err(format!("{} 包含非法路径字符", field));
    }
    Ok(trimmed.to_string())
}

pub(super) fn normalize_task_mount_paths(task: &mut SyncTask) {
    task.local_mount_root = task.local_mount_root.trim().to_string();
    task.mount_check_group_id = task.mount_check_group_id.trim().to_string();
    for mapping in &mut task.folder_mappings {
        mapping.local_mount_path = mapping.local_mount_path.trim().to_string();
    }
}

pub(super) fn normalize_task_fields(task: &mut SyncTask) {
    task.id = task.id.trim().to_string();
    task.name = task.name.trim().to_string();
    task.drive_id = task.drive_id.trim().to_string();
    task.strm_output_dir = task.strm_output_dir.trim().to_string();
    task.cloud_monitor_path = task.cloud_monitor_path.trim().to_string();
    task.cloud_monitor_folder_id = task.cloud_monitor_folder_id.trim().to_string();
    normalize_task_mount_paths(task);
    for mapping in &mut task.folder_mappings {
        mapping.cloud_path = mapping.cloud_path.trim().to_string();
        mapping.cloud_folder_id = mapping.cloud_folder_id.trim().to_string();
        mapping.strm_sub_dir = mapping.strm_sub_dir.trim().to_string();
    }
}

pub(super) fn validate_task_payload(task: &SyncTask) -> Result<(), String> {
    let name = task.name.trim();
    if name.is_empty() {
        return Err("name 不能为空".to_string());
    }
    if name.chars().count() > MAX_TASK_NAME_LEN {
        return Err(format!("name 长度不能超过 {} 个字符", MAX_TASK_NAME_LEN));
    }
    validate_no_control_chars("name", name)?;

    if !task.id.trim().is_empty() {
        validate_resource_id_str("id", &task.id)?;
    }
    if !task.drive_id.trim().is_empty() {
        validate_resource_id_str("drive_id", &task.drive_id)?;
    }
    if task.cloud_monitor_folder_id.chars().count() > MAX_CLOUD_FOLDER_ID_LEN {
        return Err(format!(
            "cloud_monitor_folder_id 长度不能超过 {} 个字符",
            MAX_CLOUD_FOLDER_ID_LEN
        ));
    }
    validate_no_control_chars("cloud_monitor_folder_id", &task.cloud_monitor_folder_id)?;

    if task.max_meta_size_mb > MAX_META_SIZE_MB {
        return Err(format!("max_meta_size_mb 不能超过 {}", MAX_META_SIZE_MB));
    }

    for (field, value) in [
        ("cloud_url_suffix", task.cloud_url_suffix.as_str()),
        ("strm_strip_prefix", task.strm_strip_prefix.as_str()),
        ("strm_exts", task.strm_exts.as_str()),
        ("meta_exts", task.meta_exts.as_str()),
        ("exclude_keywords", task.exclude_keywords.as_str()),
        ("upload_meta_whitelist", task.upload_meta_whitelist.as_str()),
        ("strm_output_dir", task.strm_output_dir.as_str()),
        ("local_mount_root", task.local_mount_root.as_str()),
        ("cloud_monitor_path", task.cloud_monitor_path.as_str()),
        ("mount_check_group_id", task.mount_check_group_id.as_str()),
    ] {
        if value.chars().count() > MAX_TASK_TEXT_FIELD_LEN {
            return Err(format!(
                "{} 长度不能超过 {} 个字符",
                field, MAX_TASK_TEXT_FIELD_LEN
            ));
        }
        validate_no_control_chars(field, value)?;
    }

    if task.folder_mappings.len() > MAX_FOLDER_MAPPINGS {
        return Err(format!(
            "folder_mappings 数量不能超过 {}",
            MAX_FOLDER_MAPPINGS
        ));
    }
    for (idx, mapping) in task.folder_mappings.iter().enumerate() {
        let field = format!("folder_mappings[{}].cloud_folder_id", idx);
        if mapping.cloud_folder_id.chars().count() > MAX_CLOUD_FOLDER_ID_LEN {
            return Err(format!(
                "{} 长度不能超过 {} 个字符",
                field, MAX_CLOUD_FOLDER_ID_LEN
            ));
        }
        validate_no_control_chars(&field, &mapping.cloud_folder_id)?;
        for (sub_name, sub_val) in [
            ("cloud_path", mapping.cloud_path.as_str()),
            ("strm_sub_dir", mapping.strm_sub_dir.as_str()),
            ("local_mount_path", mapping.local_mount_path.as_str()),
        ] {
            let sub_field = format!("folder_mappings[{}].{}", idx, sub_name);
            if sub_val.chars().count() > MAX_TASK_TEXT_FIELD_LEN {
                return Err(format!(
                    "{} 长度不能超过 {} 个字符",
                    sub_field, MAX_TASK_TEXT_FIELD_LEN
                ));
            }
            validate_no_control_chars(&sub_field, sub_val)?;
        }
    }
    validate_task_mount_and_output_paths(task)?;
    Ok(())
}

fn normalize_comparable_fs_path(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let mut collapsed = String::with_capacity(replaced.len());
    let mut prev_slash = false;
    for ch in replaced.chars() {
        if ch == '/' {
            if !prev_slash {
                collapsed.push('/');
            }
            prev_slash = true;
        } else {
            collapsed.push(ch);
            prev_slash = false;
        }
    }
    let trimmed = if collapsed.len() > 1 {
        collapsed.trim_end_matches('/')
    } else {
        collapsed.as_str()
    };
    let looks_windows_drive = trimmed.len() >= 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':';
    if cfg!(windows) || looks_windows_drive {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

fn paths_overlap_or_contain(a_raw: &str, b_raw: &str) -> bool {
    let a = normalize_comparable_fs_path(a_raw);
    let b = normalize_comparable_fs_path(b_raw);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let is_parent = |parent: &str, child: &str| -> bool {
        if parent == "/" {
            child.starts_with('/')
        } else {
            child
                .strip_prefix(parent)
                .is_some_and(|rest| rest.starts_with('/'))
        }
    };
    is_parent(&a, &b) || is_parent(&b, &a)
}

fn is_absolute_output_sub_dir(sub: &str) -> bool {
    Path::new(sub).is_absolute()
        || Path::new(sub).has_root()
        || sub.starts_with('\\')
        || (sub.len() >= 2 && sub.as_bytes()[0].is_ascii_alphabetic() && sub.as_bytes()[1] == b':')
}

pub(super) fn validate_task_mount_and_output_paths(task: &SyncTask) -> Result<(), String> {
    let mount_root = task.local_mount_root.trim();
    if task.strm_mode == StrmMode::Local {
        if task.folder_mappings.is_empty() {
            if mount_root.is_empty() {
                return Err(
                    "本地路径模式下请填写本地挂载根目录（local_mount_root），避免生成无根路径的 .strm"
                        .to_string(),
                );
            }
        } else {
            for (idx, mapping) in task.folder_mappings.iter().enumerate() {
                if mapping.local_mount_path.trim().is_empty() && mount_root.is_empty() {
                    return Err(format!(
                        "本地路径模式下第 {} 条映射未配置挂载路径，请填写任务级「本地挂载根目录」或该行的「独立挂载路径」",
                        idx + 1
                    ));
                }
            }
        }
    }

    let mut output_roots: Vec<String> = Vec::new();
    let base_out = task.strm_output_dir.trim();
    if !base_out.is_empty() {
        output_roots.push(base_out.to_string());
    }
    for mapping in &task.folder_mappings {
        let sub = mapping.strm_sub_dir.trim();
        if sub.is_empty() {
            continue;
        }
        if is_absolute_output_sub_dir(sub) {
            output_roots.push(sub.to_string());
        } else if !base_out.is_empty() {
            output_roots.push(format!(
                "{}/{}",
                base_out.trim_end_matches(['/', '\\']),
                sub.trim_start_matches(['/', '\\'])
            ));
        }
    }

    let mut mount_roots: Vec<&str> = Vec::new();
    if !mount_root.is_empty() {
        mount_roots.push(mount_root);
    }
    for mapping in &task.folder_mappings {
        let mp = mapping.local_mount_path.trim();
        if !mp.is_empty() {
            mount_roots.push(mp);
        }
    }

    for out_dir in &output_roots {
        for mnt_dir in &mount_roots {
            if paths_overlap_or_contain(out_dir, mnt_dir) {
                return Err(format!(
                    "STRM 输出目录 '{}' 不能与本地挂载目录 '{}' 重合或互相包含，否则会导致 .strm 写入网盘挂载盘并误上传至云端",
                    out_dir, mnt_dir
                ));
            }
        }
    }
    Ok(())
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
    let cfg = st.coord.db.load_config().map_err(task_internal_err)?;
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
        .map_err(task_internal_err)?;
    check_outcome.map_err(bad_request_err)
}

pub(super) async fn validate_task_local_roots(
    st: &ApiState,
    task: &SyncTask,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法校验任务目录",
        ));
    }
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
            && (Path::new(sub).is_absolute()
                || Path::new(sub).has_root()
                || sub.starts_with('\\')
                || sub.contains(':'))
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
            Err(join_err) => {
                tracing::error!(error = %join_err, "Task local root validation worker failed");
                Err(err_resp(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "任务目录校验内部异常",
                ))
            }
        }
    })
    .await;

    match validation_res {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(err),
        Err(_) => Err(err_resp(
            StatusCode::GATEWAY_TIMEOUT,
            "任务目录校验超时（12s，疑似挂载卡死）",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TaskFolderMapping;

    fn local_task(out: &str, mount: &str) -> SyncTask {
        SyncTask {
            name: "Drama".into(),
            strm_mode: StrmMode::Local,
            strm_output_dir: out.into(),
            local_mount_root: mount.into(),
            ..Default::default()
        }
    }

    #[test]
    fn local_mode_rejects_empty_mount_roots() {
        let t = local_task("/E/Drama", "");
        let err = validate_task_payload(&t).unwrap_err();
        assert!(err.contains("local_mount_root"));

        let mut mapped = local_task("/E/Drama", "");
        mapped.folder_mappings.push(TaskFolderMapping {
            cloud_path: "/ansgwrt/EMBY/Drama".into(),
            cloud_folder_id: "f1".into(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        });
        assert!(validate_task_payload(&mapped).is_err());

        mapped.folder_mappings[0].local_mount_path = "/Y/Drama".into();
        assert!(validate_task_payload(&mapped).is_ok());
    }

    #[test]
    fn rejects_overlapping_output_and_mount_paths() {
        assert!(validate_task_payload(&local_task("/Y/Drama", "/Y/Drama")).is_err());
        assert!(validate_task_payload(&local_task("/Y/Drama/", "/Y")).is_err());
        assert!(validate_task_payload(&local_task("/Y", "/Y/Drama")).is_err());

        let mut via_sub = local_task("/E/Drama", "/Y/Drama");
        via_sub.folder_mappings.push(TaskFolderMapping {
            cloud_path: "/ansgwrt/EMBY/Drama".into(),
            cloud_folder_id: "f1".into(),
            strm_sub_dir: "/Y/Drama".into(),
            local_mount_path: String::new(),
        });
        assert!(validate_task_payload(&via_sub).is_err());

        // Non-overlapping sibling paths must remain allowed.
        assert!(validate_task_payload(&local_task("/E/Drama", "/Y/Drama")).is_ok());
        assert!(validate_task_payload(&local_task("/E/Drama", "/E/Drama2")).is_ok());
    }
}
