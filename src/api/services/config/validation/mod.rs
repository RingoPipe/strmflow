mod mount_checks;
mod paths;
mod sections;
mod url;

pub(super) use mount_checks::check_removed_mount_checks_bound_tasks;
pub(in crate::api) use paths::validate_safe_path_no_traversal;
pub(in crate::api) use url::validate_strm_base_url_optional;

use crate::models::AppConfig;

pub(in crate::api) fn validate_app_config(cfg: &AppConfig) -> Result<(), String> {
    sections::validate_core_and_logging_config(cfg)?;
    sections::validate_urls_and_integrations_config(cfg)?;
    sections::validate_local_paths_config(cfg)
}
