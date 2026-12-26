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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_monitor_prefix_handles_slashes_backslashes_and_drive_prefix() {
        assert_eq!(
            SyncCoordinator::normalize_monitor_prefix("Media", ""),
            "/Media"
        );
        assert_eq!(
            SyncCoordinator::normalize_monitor_prefix("Media", "  ///  "),
            "/Media"
        );
        assert_eq!(
            SyncCoordinator::normalize_monitor_prefix("Media", "Media"),
            "/Media"
        );
        assert_eq!(
            SyncCoordinator::normalize_monitor_prefix("Media", r"\Media\Movies\4K\"),
            "/Media/Movies/4K"
        );
        assert_eq!(
            SyncCoordinator::normalize_monitor_prefix("Media", "Media2/Movies"),
            "/Media/Media2/Movies"
        );
    }

    #[test]
    fn strip_monitor_scope_distinguishes_exact_child_and_sibling_prefixes() {
        assert_eq!(
            SyncCoordinator::strip_monitor_scope("/Media/Movies/", "/Media/Movies"),
            Some(String::new())
        );
        assert_eq!(
            SyncCoordinator::strip_monitor_scope("/Media/Movies/SciFi/Dune.mkv", "/Media/Movies/"),
            Some("SciFi/Dune.mkv".to_string())
        );
        assert_eq!(
            SyncCoordinator::strip_monitor_scope("/Media/Movies2/Dune.mkv", "/Media/Movies"),
            None
        );
    }
}
