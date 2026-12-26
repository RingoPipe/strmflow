use super::cleanup::stop_watch_channel_best_effort;
use crate::api::drives::{drive_internal_err, validate_drive_id};
use crate::api::{err_resp, ApiResult, ApiState};
use crate::db::WatchChannelCas;
use crate::models::DriveRecord;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};

fn build_watch_callback_url(public_url: &str, webhook_path: &str) -> String {
    format!(
        "{}/{}",
        public_url.trim().trim_end_matches('/'),
        webhook_path.trim().trim_start_matches('/')
    )
}

fn has_valid_https_public_url(public_url: &str) -> bool {
    let trimmed = public_url.trim();
    if !trimmed.starts_with("https://") || trimmed.starts_with("https:///") {
        return false;
    }
    url::Url::parse(trimmed)
        .ok()
        .is_some_and(|u| u.scheme() == "https" && u.host_str().is_some_and(|h| !h.is_empty()))
}

pub(in crate::api::drives) async fn register_drive_watch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let drive_id = validate_drive_id(&id)?;
    let cfg = st.coord.db.load_config().map_err(drive_internal_err)?;
    if !has_valid_https_public_url(&cfg.server.public_url) {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "注册 Google Drive Webhook 要求在「系统全局设置」填写以 https:// 开头的公网回调域名",
        ));
    }
    let id_for_db = drive_id.to_string();
    let (drive_opt, acc_opt) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&id_for_db)? else {
                return Ok((None, None));
            };
            let watch_acc_id = drive.effective_watch_account_id().to_string();
            let acc = db.get_account(&watch_acc_id)?;
            Ok((Some(drive), acc))
        })
        .await
        .map_err(drive_internal_err)?;
    let mut drive = drive_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    if !drive.provider_type.capabilities().supports_push_watch {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "当前网盘来源不支持 Google Push 实时通道",
        ));
    }
    let acc = acc_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Webhook 通知账号不存在"))?;

    if drive.start_page_token.trim().is_empty() || drive.total_nodes <= 0 {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "请先执行一次「全量拉取目录树」建立本地目录索引后再注册 Google Push 实时通道（空树下开启增量会导致全部文件变成孤儿节点）",
        ));
    }
    let old_channel_id = drive.watch_channel_id.clone();
    let old_resource_id = drive.watch_resource_id.clone();
    let expected_watch_account_id = drive.effective_watch_account_id().to_string();
    let callback = build_watch_callback_url(&cfg.server.public_url, &cfg.server.gd_webhook_path);
    let reg = st
        .coord
        .gdrive
        .drive()
        .register_watch_channel_interactive(
            &acc,
            &drive.drive_id,
            drive.is_team_drive,
            &drive.start_page_token,
            &callback,
            &cfg.server.gd_webhook_secret,
        )
        .await
        .map_err(drive_internal_err)?;

    let cas_result = st
        .coord
        .db
        .compare_and_swap_watch_channel(WatchChannelCas {
            drive_id: drive.drive_id.clone(),
            expected_channel_id: old_channel_id.clone(),
            expected_resource_id: old_resource_id.clone(),
            expected_watch_account_id,
            new_channel_id: reg.channel_id.clone(),
            new_resource_id: reg.resource_id.clone(),
            new_expiration: Some(reg.expiration_ms),
        })
        .await;

    match cas_result {
        Ok(true) => {
            crate::engine::clear_watch_renewal_throttle(&st.coord, drive_id);
            st.coord.clear_watch_health(drive_id);
            drive.watch_channel_id = reg.channel_id;
            drive.watch_resource_id = reg.resource_id;
            drive.watch_expiration = Some(reg.expiration_ms);
        }
        Ok(false) => {
            stop_watch_channel_best_effort(
                &st.coord,
                &acc,
                &drive.drive_id,
                &reg.channel_id,
                &reg.resource_id,
                "Failed to stop orphaned watch channel after CAS conflict",
            )
            .await;
            return Err(err_resp(
                StatusCode::CONFLICT,
                "网盘 Push 通道状态已被并发操作变更，请刷新后重试",
            ));
        }
        Err(err) => {
            stop_watch_channel_best_effort(
                &st.coord,
                &acc,
                &drive.drive_id,
                &reg.channel_id,
                &reg.resource_id,
                "Failed to stop leaked watch channel after DB persistence error",
            )
            .await;
            return Err(drive_internal_err(err));
        }
    }

    // Stop previous watch channel ONLY AFTER the new channel is registered and persisted
    if old_channel_id != drive.watch_channel_id {
        stop_watch_channel_best_effort(
            &st.coord,
            &acc,
            &drive.drive_id,
            &old_channel_id,
            &old_resource_id,
            "Failed to stop replaced watch channel after registration",
        )
        .await;
    }

    st.coord.emit_log(
        "SUCCESS",
        "WebhookWatch",
        format!(
            "网盘 '{}' 已通过通知账号「{}」成功注册 Google Push 实时通道",
            drive.drive_name, acc.name
        ),
    );
    let drive = st
        .coord
        .db
        .get_drive(drive_id)
        .await
        .map_err(drive_internal_err)?
        .unwrap_or(drive);
    Ok(Json(drive.redacted_for_api()))
}

#[cfg(test)]
mod tests {
    use super::{build_watch_callback_url, has_valid_https_public_url};

    #[test]
    fn build_watch_callback_url_normalizes_slashes() {
        assert_eq!(
            build_watch_callback_url("https://example.com/", "/api/gd-webhook"),
            "https://example.com/api/gd-webhook"
        );
        assert_eq!(
            build_watch_callback_url("https://example.com///", "///gd-webhook"),
            "https://example.com/gd-webhook"
        );
        assert_eq!(
            build_watch_callback_url("https://example.com", "gd-webhook"),
            "https://example.com/gd-webhook"
        );
    }

    #[test]
    fn has_valid_https_public_url_rejects_empty_http_and_hostless_urls() {
        assert!(has_valid_https_public_url("https://example.com"));
        assert!(has_valid_https_public_url(
            "  https://example.com:8443/base  "
        ));
        assert!(!has_valid_https_public_url(""));
        assert!(!has_valid_https_public_url("   "));
        assert!(!has_valid_https_public_url("http://example.com"));
        assert!(!has_valid_https_public_url("https://"));
        assert!(!has_valid_https_public_url("https:///only-path"));
    }
}
