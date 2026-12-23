pub(super) fn oversized_meta_source_label(use_local_mount: bool) -> &'static str {
    if use_local_mount {
        "local_mount"
    } else {
        "cloud"
    }
}

pub(super) fn format_oversized_skip_sample_action(
    rel_path: &str,
    file_size: i64,
    limit_mb: u64,
) -> String {
    let size_mb = file_size as f64 / (1024.0 * 1024.0);
    format!(
        "[跳过超大元数据] {} ({:.1} MB > {} MB)",
        rel_path, size_mb, limit_mb
    )
}

pub(super) fn resolve_oversized_item_key(file_id: &str, rel_path: &str) -> String {
    if !file_id.is_empty() {
        file_id.to_string()
    } else {
        rel_path.to_string()
    }
}
