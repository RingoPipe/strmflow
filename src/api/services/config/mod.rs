mod fs_validation;
mod merge;
mod persistence;
mod secrets;
mod validation;

#[cfg(test)]
pub(in crate::api) use secrets::merge_preserved_config_secrets;
pub(in crate::api) use validation::{
    validate_app_config, validate_safe_path_no_traversal, validate_strm_base_url_optional,
};

use super::{internal_service_err, ServiceError};
use crate::api::ApiState;
use crate::models::{normalize_brand_icon, AppConfig};
use fs_validation::{collect_mount_sign_files_to_probe, validate_config_blocking_fs_paths};
use persistence::{
    apply_committed_config_runtime, commit_config_update, hash_pending_password_if_needed,
    CommitConfigInput, PreparedGdrivePolicy,
};
use secrets::prepare_preserved_config_secrets;
use validation::check_removed_mount_checks_bound_tasks;

pub(in crate::api) async fn put_config_service(
    st: &ApiState,
    incoming: AppConfig,
    restore: bool,
) -> Result<AppConfig, ServiceError> {
    let existing = st.coord.db.load_config().map_err(internal_service_err)?;
    let raw_incoming = incoming.clone();
    let prepared = prepare_preserved_config_secrets(incoming, &existing, !restore);
    let mut cfg = prepared.config;
    cfg.server.brand_icon = normalize_brand_icon(&cfg.server.brand_icon);
    validate_app_config(&cfg).map_err(ServiceError::BadRequest)?;

    let mount_checks_changed = cfg.mount_checks != existing.mount_checks;
    if !restore && mount_checks_changed {
        let tasks = st
            .coord
            .db
            .list_tasks()
            .await
            .map_err(internal_service_err)?;
        check_removed_mount_checks_bound_tasks(&existing.mount_checks, &cfg.mount_checks, &tasks)
            .map_err(ServiceError::Conflict)?;
    }

    let hashed_new_password =
        hash_pending_password_if_needed(st, prepared.pending_plaintext_password).await?;
    if let Some(ref hashed) = hashed_new_password {
        cfg.auth.password = hashed.clone();
    }

    let (mount_policy, mount_sign_files_to_probe) =
        collect_mount_sign_files_to_probe(st, &cfg, &existing)?;
    let validated_for_log_dir = cfg.logging.log_dir.trim().to_string();
    let validated_log_dir = validate_config_blocking_fs_paths(
        st,
        &cfg,
        &existing,
        restore,
        mount_policy,
        mount_sign_files_to_probe,
    )
    .await?;

    let prepared_gdrive = PreparedGdrivePolicy {
        proxy_url: cfg.google.proxy_url.trim().to_string(),
        qps_bits: cfg.google.qps_limit.to_bits(),
        block_private: cfg.server.block_private_outbound,
        allowlist: cfg.server.outbound_allowlist.clone(),
        prepared: st
            .coord
            .gdrive
            .prepare_reconfigure(
                &cfg.google.proxy_url,
                cfg.google.qps_limit,
                cfg.server.block_private_outbound,
                &cfg.server.outbound_allowlist,
            )
            .map_err(internal_service_err)?,
    };

    let committed = commit_config_update(
        st,
        CommitConfigInput {
            cfg,
            existing,
            raw_incoming,
            hashed_new_password,
            restore,
            mount_checks_changed,
        },
    )
    .await?;

    apply_committed_config_runtime(
        st,
        &committed,
        prepared_gdrive,
        &validated_for_log_dir,
        validated_log_dir,
    )
    .await;

    Ok(committed.saved_cfg)
}
