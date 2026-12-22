use super::super::{internal_service_err, ServiceError};
use super::merge::merge_config_diff;
use super::secrets::prepare_preserved_config_secrets;
use super::validation::{check_removed_mount_checks_bound_tasks, validate_app_config};
use crate::api::{ApiState, WEBHOOK_CONFIG_GRACE_WINDOW};
use crate::filemanager;
use crate::models::{hash_password, normalize_brand_icon, AppConfig};
use std::path::PathBuf;

pub(super) async fn hash_pending_password_if_needed(
    st: &ApiState,
    pending_plaintext_password: Option<String>,
) -> Result<Option<String>, ServiceError> {
    let Some(raw_password) = pending_plaintext_password else {
        return Ok(None);
    };
    let permit = std::sync::Arc::clone(&st.login_verify_semaphore)
        .try_acquire_owned()
        .map_err(|_| ServiceError::TooManyRequests("密码加密处理繁忙，请稍后重试".to_string()))?;
    let hashed = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        hash_password(&raw_password)
    })
    .await
    .map_err(|join_err| internal_service_err(format!("密码加密任务异常: {}", join_err)))?;
    Ok(Some(hashed))
}

pub(super) struct CommitConfigInput {
    pub(super) cfg: AppConfig,
    pub(super) existing: AppConfig,
    pub(super) raw_incoming: AppConfig,
    pub(super) hashed_new_password: Option<String>,
    pub(super) restore: bool,
    pub(super) mount_checks_changed: bool,
}

pub(super) struct CommittedConfigOutcome {
    pub(super) saved_cfg: AppConfig,
    pub(super) auth_changed: bool,
    pub(super) commit_seq: u64,
    pub(super) webhook_changed: bool,
}

pub(super) async fn commit_config_update(
    st: &ApiState,
    input: CommitConfigInput,
) -> Result<CommittedConfigOutcome, ServiceError> {
    let CommitConfigInput {
        cfg,
        existing,
        raw_incoming,
        hashed_new_password,
        restore,
        mount_checks_changed,
    } = input;
    let coord_for_db = st.coord.clone();
    let webhook_grace = std::sync::Arc::clone(&st.webhook_grace);

    let (saved_cfg, commit_outcome) = st
        .coord
        .db
        .run_blocking_write(move |db| {
            let live_tasks = if !restore && mount_checks_changed {
                Some(db.list_tasks()?)
            } else {
                None
            };
            db.update_config_if_changed(move |live| {
                let prev_public_url = live.server.public_url.trim().to_string();
                let prev_webhook_path = live.server.gd_webhook_path.clone();
                let prev_webhook_secret = live.server.gd_webhook_secret.trim().to_string();
                let (candidate, auth_changed) = if !restore {
                    let mut candidate = live.clone();
                    let auth_changed = merge_config_diff(
                        &mut candidate,
                        cfg,
                        &existing,
                        raw_incoming,
                        hashed_new_password,
                    );
                    (candidate, auth_changed)
                } else {
                    let mut restored =
                        prepare_preserved_config_secrets(raw_incoming, live, false).config;
                    restored.server.brand_icon = normalize_brand_icon(&restored.server.brand_icon);
                    if let Some(hashed) = hashed_new_password {
                        restored.auth.password = hashed;
                    } else if restored.auth.password.is_empty() {
                        restored.auth.password = cfg.auth.password;
                    }
                    let auth_changed = restored.auth.api_token != live.auth.api_token
                        || restored.auth.password != live.auth.password
                        || restored.auth.username != live.auth.username
                        || (!live.auth.enabled && restored.auth.enabled);
                    (restored, auth_changed)
                };
                if let Err(msg) = validate_app_config(&candidate) {
                    return Ok((false, Err(ServiceError::BadRequest(msg))));
                }
                if let Some(tasks) = live_tasks.as_deref() {
                    if let Err(msg) = check_removed_mount_checks_bound_tasks(
                        &live.mount_checks,
                        &candidate.mount_checks,
                        tasks,
                    ) {
                        return Ok((false, Err(ServiceError::Conflict(msg))));
                    }
                }
                *live = candidate;
                let public_url_changed = live.server.public_url.trim() != prev_public_url;
                let path_changed = live.server.gd_webhook_path != prev_webhook_path;
                let secret_changed = live.server.gd_webhook_secret.trim() != prev_webhook_secret;
                let webhook_changed = public_url_changed || path_changed || secret_changed;
                if webhook_changed {
                    let prev_path = path_changed.then_some(prev_webhook_path);
                    let prev_secret = secret_changed
                        .then_some(prev_webhook_secret)
                        .filter(|s| !s.is_empty());
                    webhook_grace.lock().record_config_change(
                        prev_path,
                        prev_secret,
                        WEBHOOK_CONFIG_GRACE_WINDOW,
                    );
                }
                let commit_seq = coord_for_db.next_config_commit_seq();
                Ok((true, Ok((auth_changed, commit_seq, webhook_changed))))
            })
        })
        .await
        .map_err(internal_service_err)?;

    let (auth_changed, commit_seq, webhook_changed) = commit_outcome?;
    Ok(CommittedConfigOutcome {
        saved_cfg,
        auth_changed,
        commit_seq,
        webhook_changed,
    })
}

pub(super) struct PreparedGdrivePolicy {
    pub(super) proxy_url: String,
    pub(super) qps_bits: u64,
    pub(super) block_private: bool,
    pub(super) allowlist: Vec<String>,
    pub(super) prepared: crate::gdrive::PreparedGDriveReconfigure,
}

pub(super) async fn apply_committed_config_runtime(
    st: &ApiState,
    committed: &CommittedConfigOutcome,
    prepared_gdrive: PreparedGdrivePolicy,
    validated_for_log_dir: &str,
    validated_log_dir: Result<PathBuf, String>,
) {
    let saved_cfg = &committed.saved_cfg;
    let final_gdrive = if saved_cfg.google.proxy_url.trim() == prepared_gdrive.proxy_url
        && saved_cfg.google.qps_limit.to_bits() == prepared_gdrive.qps_bits
        && saved_cfg.server.block_private_outbound == prepared_gdrive.block_private
        && saved_cfg.server.outbound_allowlist == prepared_gdrive.allowlist
    {
        Some(prepared_gdrive.prepared)
    } else {
        match st.coord.gdrive.prepare_reconfigure(
            &saved_cfg.google.proxy_url,
            saved_cfg.google.qps_limit,
            saved_cfg.server.block_private_outbound,
            &saved_cfg.server.outbound_allowlist,
        ) {
            Ok(prepared) => Some(prepared),
            Err(err) => {
                tracing::error!(
                    commit_seq = committed.commit_seq,
                    error = %err,
                    "Failed to prepare GoogleDriveHub reconfiguration for committed config; skipping gdrive reconfigure to avoid applying stale policy"
                );
                None
            }
        }
    };

    let final_validated_log_dir = if saved_cfg.logging.log_dir.trim() == validated_for_log_dir {
        validated_log_dir
    } else if saved_cfg.logging.log_dir.trim().is_empty() {
        filemanager::validate_log_dir(&st.coord, &saved_cfg.logging.log_dir)
            .map_err(|e| e.to_string())
    } else {
        let coord_for_log = st.coord.clone();
        let saved_log_dir = saved_cfg.logging.log_dir.clone();
        filemanager::run_blocking_fs(
            &st.coord,
            filemanager::BlockingFsTier::Interactive,
            "校验日志目录",
            move || filemanager::validate_log_dir(&coord_for_log, &saved_log_dir),
        )
        .await
        .map_err(|e| e.to_string())
    };

    st.coord.apply_committed_runtime_policies(
        committed.commit_seq,
        final_gdrive,
        saved_cfg.google.list_delay_ms,
        saved_cfg.server.block_private_outbound,
        &saved_cfg.server.outbound_allowlist,
        saved_cfg.logging.clone(),
        final_validated_log_dir,
    );
    if committed.auth_changed {
        st.auth_sessions.lock().clear();
    }
    if committed.webhook_changed && !st.is_shutting_down() {
        let _ = crate::engine::schedule_watch_reconciliation(&st.coord);
    }
    st.coord
        .emit_log("INFO", "Config", "系统配置与插件参数已保存生效");
}
