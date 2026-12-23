use crate::engine::SyncCoordinator;

impl SyncCoordinator {
    pub fn normalize_monitor_prefix(drive_name: &str, raw_monitor_path: &str) -> String {
        let clean = raw_monitor_path.trim().replace('\\', "/");
        let trimmed = clean.trim_matches('/');
        if trimmed.is_empty() {
            return format!("/{}", drive_name);
        }
        if trimmed == drive_name || trimmed.starts_with(&format!("{}/", drive_name)) {
            format!("/{}", trimmed)
        } else {
            format!("/{}/{}", drive_name, trimmed)
        }
    }

    pub fn strip_monitor_scope(full_cloud_path: &str, monitor_prefix: &str) -> Option<String> {
        let p = full_cloud_path.trim_end_matches('/');
        let m = monitor_prefix.trim_end_matches('/');
        if p == m {
            return Some(String::new());
        }
        let with_slash = format!("{}/", m);
        if p.starts_with(&with_slash) {
            return Some(p[with_slash.len()..].to_string());
        }
        None
    }
}
