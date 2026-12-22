use crate::api::{err_resp, internal_err, ApiResult, ApiState};
use crate::db::WatchChannelCas;
use crate::models::{DriveRecord, GoogleAccount};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};

async fn stop_watch_channel_best_effort(
    coord: &crate::engine::SyncCoordinator,
    acc: &GoogleAccount,
    drive_id: &str,
    channel_id: &str,
    resource_id: &str,
    warn_message: &'static str,
) {
    if channel_id.is_empty() || resource_id.is_empty() {
        return;
    }
    if let Err(stop_err) = coord
        .gdrive
        .drive()
        .stop_watch_channel_interactive(acc, channel_id, resource_id)
        .await
    {
        tracing::warn!(
            drive_id = %drive_id,
            channel_id = %channel_id,
            error = %stop_err,
            "{warn_message}"
        );
    }
}

pub(crate) async fn stop_cleared_watch_targets(
    coord: &crate::engine::SyncCoordinator,
    targets: &[crate::db::ClearedWatchTarget],
) {
    for target in targets {
        crate::engine::clear_watch_renewal_throttle(coord, &target.drive_id);
        if target.watch.channel_id.is_empty() || target.watch.resource_id.is_empty() {
            continue;
        }
        let Some(acc) = target.account.as_ref() else {
            tracing::warn!(
                drive_id = %target.drive_id,
                account_id = %target.watch.account_id,
                channel_id = %target.watch.channel_id,
                "Skipping remote watch channel teardown because owning account record was unavailable"
            );
            continue;
        };
        if let Err(err) = coord
            .gdrive
            .drive()
            .stop_watch_channel_interactive(
                acc,
                &target.watch.channel_id,
                &target.watch.resource_id,
            )
            .await
        {
            tracing::warn!(
                drive_id = %target.drive_id,
                account_id = %acc.id,
                channel_id = %target.watch.channel_id,
                error = %err,
                "Best-effort remote watch channel teardown failed after local cleanup"
            );
        }
    }
}

pub(super) async fn register_drive_watch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    if cfg.server.public_url.trim().is_empty() || !cfg.server.public_url.starts_with("https://") {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "注册 Google Drive Webhook 要求在「系统全局设置」填写以 https:// 开头的公网回调域名",
        ));
    }
    let id_for_db = id.clone();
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
        .map_err(internal_err)?;
    let mut drive = drive_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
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
    let callback = format!(
        "{}/{}",
        cfg.server.public_url.trim_end_matches('/'),
        cfg.server.gd_webhook_path.trim_start_matches('/')
    );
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
        .map_err(internal_err)?;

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
            crate::engine::clear_watch_renewal_throttle(&st.coord, &id);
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
            return Err(internal_err(err));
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
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .unwrap_or(drive);
    Ok(Json(drive))
}

pub(super) async fn stop_drive_watch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let id_for_db = id.clone();
    let cleared_opt = st
        .coord
        .db
        .run_blocking_write(move |db| {
            let Some(outcome) = db.clear_drive_watch_channel(&id_for_db)? else {
                return Ok(None);
            };
            let acc = outcome
                .cleared_watch
                .as_ref()
                .and_then(|c| db.get_account(&c.account_id).ok().flatten());
            Ok(Some((outcome.drive, outcome.cleared_watch, acc)))
        })
        .await
        .map_err(internal_err)?;

    let (drive, cleared_watch, acc_opt) =
        cleared_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    crate::engine::clear_watch_renewal_throttle(&st.coord, &id);
    if let (Some(cleared), Some(acc)) = (cleared_watch, acc_opt) {
        stop_watch_channel_best_effort(
            &st.coord,
            &acc,
            &drive.drive_id,
            &cleared.channel_id,
            &cleared.resource_id,
            "Failed to stop Google Drive watch channel",
        )
        .await;
    }
    Ok(Json(drive))
}
