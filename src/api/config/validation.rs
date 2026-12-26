use crate::api::services::config::{
    validate_safe_path_no_traversal, validate_strm_base_url_optional,
};
use crate::models::SyncTask;

const MAX_TASK_FOLDER_MAPPINGS: usize = 256;

pub(in crate::api) fn validate_sync_task(task: &SyncTask) -> Result<(), String> {
    if task.folder_mappings.len() > MAX_TASK_FOLDER_MAPPINGS {
        return Err(format!(
            "folder_mappings 数量不能超过 {MAX_TASK_FOLDER_MAPPINGS}"
        ));
    }
    if !task.max_delete_ratio.is_finite()
        || task.max_delete_ratio < 0.0
        || task.max_delete_ratio > 1.0
    {
        return Err("max_delete_ratio 必须在 0.0 到 1.0 之间".to_string());
    }
    if task.max_delete_count > 1_000_000 {
        return Err("max_delete_count 不能超过 1000000".to_string());
    }
    if task.num_threads > 512 {
        return Err("num_threads 不能超过 512".to_string());
    }
    if task.meta_download_cap > 512 {
        return Err("meta_download_cap 不能超过 512".to_string());
    }
    if task.meta_upload_streams > 512 {
        return Err("meta_upload_streams 不能超过 512".to_string());
    }
    if task.meta_upload_cap > 512 {
        return Err("meta_upload_cap 不能超过 512".to_string());
    }
    if task.poll_interval_seconds > 2_592_000 {
        return Err("poll_interval_seconds 不能超过 2592000".to_string());
    }
    if task.full_sync_interval_hours > 8_760 {
        return Err("full_sync_interval_hours 不能超过 8760".to_string());
    }
    if task.min_video_size_mb > 1_048_576 {
        return Err("min_video_size_mb 不能超过 1048576".to_string());
    }
    if task.max_meta_size_mb > 1_048_576 {
        return Err("max_meta_size_mb 不能超过 1048576".to_string());
    }

    validate_safe_path_no_traversal("strm_output_dir", &task.strm_output_dir, false)?;
    validate_safe_path_no_traversal("local_mount_root", &task.local_mount_root, true)?;
    validate_safe_path_no_traversal("cloud_monitor_path", &task.cloud_monitor_path, true)?;
    validate_safe_path_no_traversal("strm_strip_prefix", &task.strm_strip_prefix, true)?;
    validate_strm_base_url_optional("cloud_base_url", &task.cloud_base_url)?;
    validate_strm_base_url_optional("cloud_url_suffix", &task.cloud_url_suffix)?;

    for (idx, m) in task.folder_mappings.iter().enumerate() {
        validate_safe_path_no_traversal(
            &format!("folder_mappings[{}].cloud_path", idx),
            &m.cloud_path,
            true,
        )?;
        validate_safe_path_no_traversal(
            &format!("folder_mappings[{}].strm_sub_dir", idx),
            &m.strm_sub_dir,
            true,
        )?;
        validate_safe_path_no_traversal(
            &format!("folder_mappings[{}].local_mount_path", idx),
            &m.local_mount_path,
            true,
        )?;
    }

    Ok(())
}
