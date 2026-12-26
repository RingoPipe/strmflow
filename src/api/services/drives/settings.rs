use super::super::{bad_request_service_err, ServiceError};
use crate::engine::SyncCoordinator;
use crate::models::{CloudProviderType, DriveRecord, GoogleAccount};

pub(in crate::api) struct DriveUpdateInput {
    pub account_id: Option<String>,
    pub watch_account_id: Option<String>,
    pub pool_id: Option<String>,
    pub pull_concurrency_mode: Option<String>,
    pub pull_concurrency: Option<usize>,
    pub pull_stream_cap: Option<usize>,
    pub drive_name: Option<String>,
    pub remark: String,
    pub provider_type: Option<CloudProviderType>,
    pub provider_config_json: Option<String>,
}

pub(in crate::api) struct DriveUpdateOutcome {
    pub drive: DriveRecord,
    pub notice: Option<String>,
}

struct PreparedDriveSettingsUpdate {
    outcome: crate::db::DriveSettingsUpdateOutcome,
    new_acc_name: Option<String>,
    new_watch_acc_name: Option<String>,
    old_watch_acc: Option<GoogleAccount>,
    new_eff_watch_label: Option<String>,
}

async fn prepare_drive_settings_update(
    coord: &SyncCoordinator,
    id: &str,
    req: DriveUpdateInput,
) -> Result<PreparedDriveSettingsUpdate, ServiceError> {
    let id_owned = id.to_string();
    coord
        .db
        .run_blocking_write(
            move |db| -> anyhow::Result<Result<PreparedDriveSettingsUpdate, ServiceError>> {
                let Some(current) = db.get_drive(&id_owned)? else {
                    return Ok(Err(ServiceError::NotFound("网盘不存在".to_string())));
                };
                if req
                    .provider_type
                    .is_some_and(|pt| pt != current.provider_type)
                {
                    return Ok(Err(ServiceError::BadRequest(
                        "不支持修改已有网盘的源类型，请删除后重新创建".to_string(),
                    )));
                }

                let mut new_acc_name: Option<String> = None;
                if let Some(new_acc_id) = req
                    .account_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if new_acc_id != current.account_id {
                        let Some(new_acc) = db.get_account(new_acc_id)? else {
                            return Ok(Err(ServiceError::BadRequest(
                                "目标 Google 账号不存在".to_string(),
                            )));
                        };
                        new_acc_name = Some(new_acc.name);
                    }
                }

                let mut new_watch_acc_name: Option<String> = None;
                if let Some(wid) = req.watch_account_id.as_deref().map(str::trim) {
                    if !wid.is_empty() && wid != current.watch_account_id {
                        let Some(watch_acc) = db.get_account(wid)? else {
                            return Ok(Err(ServiceError::BadRequest(
                                "目标 Webhook 通知账号不存在".to_string(),
                            )));
                        };
                        new_watch_acc_name = Some(watch_acc.name);
                    }
                }

                if let Some(pid) = req.pool_id.as_deref().map(str::trim) {
                    if !pid.is_empty() && db.get_pool(pid)?.is_none() {
                        return Ok(Err(ServiceError::BadRequest("目标号池不存在".to_string())));
                    }
                }

                let settings = crate::db::DriveSettingsUpdate {
                    account_id: req.account_id,
                    watch_account_id: req.watch_account_id,
                    pool_id: req.pool_id,
                    pull_concurrency_mode: req.pull_concurrency_mode,
                    pull_concurrency: req.pull_concurrency,
                    pull_stream_cap: req.pull_stream_cap,
                    drive_name: req.drive_name,
                    remark: req.remark,
                    provider_type: req.provider_type,
                    provider_config_json: req.provider_config_json,
                };
                let Some(outcome) = db.update_drive_settings(&id_owned, &settings)? else {
                    return Ok(Err(ServiceError::NotFound("网盘不存在".to_string())));
                };

                let (old_watch_acc, new_eff_watch_label) =
                    if let Some(ref cleared) = outcome.cleared_watch {
                        let old_acc = db.get_account(&cleared.account_id).ok().flatten();
                        let new_eff_id = outcome.drive.effective_watch_account_id().to_string();
                        let label = db
                            .get_account(&new_eff_id)
                            .ok()
                            .flatten()
                            .map(|a| a.name)
                            .unwrap_or(new_eff_id);
                        (old_acc, Some(label))
                    } else {
                        (None, None)
                    };

                Ok(Ok(PreparedDriveSettingsUpdate {
                    outcome,
                    new_acc_name,
                    new_watch_acc_name,
                    old_watch_acc,
                    new_eff_watch_label,
                }))
            },
        )
        .await
        .map_err(bad_request_service_err)?
}

async fn finalize_drive_settings_update(
    coord: &SyncCoordinator,
    prepared: PreparedDriveSettingsUpdate,
) -> DriveUpdateOutcome {
    let PreparedDriveSettingsUpdate {
        outcome,
        new_acc_name,
        new_watch_acc_name,
        old_watch_acc,
        new_eff_watch_label,
    } = prepared;
    let drive = outcome.drive;

    if let Some(acc_name) = new_acc_name {
        coord.emit_log(
            "INFO",
            "Drive",
            format!(
                "网盘 '{}' ({}) 已换绑主账号 -> '{}'",
                outcome.old_drive_name, drive.drive_id, acc_name
            ),
        );
    }

    if drive.watch_account_id.is_empty() && !outcome.old_watch_account_id.is_empty() {
        coord.emit_log(
            "INFO",
            "Drive",
            format!(
                "网盘 '{}' 已清除独立 Push 通知账号（回落跟随主账号）",
                outcome.old_drive_name
            ),
        );
    } else if let Some(watch_name) = new_watch_acc_name {
        coord.emit_log(
            "INFO",
            "Drive",
            format!(
                "网盘 '{}' ({}) 已切换 Webhook/增量通知账号 -> '{}'",
                outcome.old_drive_name, drive.drive_id, watch_name
            ),
        );
    }

    let mut notice: Option<String> = None;
    if let Some(cleared) = outcome.cleared_watch {
        if let Some(old_acc) = old_watch_acc {
            if !cleared.channel_id.is_empty() && !cleared.resource_id.is_empty() {
                if let Err(stop_err) = coord
                    .gdrive
                    .drive()
                    .stop_watch_channel_interactive(
                        &old_acc,
                        &cleared.channel_id,
                        &cleared.resource_id,
                    )
                    .await
                {
                    tracing::warn!(
                        drive_id = %drive.drive_id,
                        channel_id = %cleared.channel_id,
                        error = %stop_err,
                        "Failed to stop previous watch channel after watch account update"
                    );
                }
            }
        }
        let new_label =
            new_eff_watch_label.unwrap_or_else(|| drive.effective_watch_account_id().to_string());
        notice = Some(format!(
            "Push 通知账号已变更为「{}」，原有 Push 通道已停用，请点击「注册Push」以新通知账号重新开启",
            new_label
        ));
    }

    if drive.drive_name != outcome.old_drive_name {
        coord.emit_log(
            "WARN",
            "Drive",
            format!(
                "网盘名称已从 '{}' 修改为 '{}'，目录树根节点名已同步更新，请核对依赖旧前缀的同步任务与 Rclone 映射",
                outcome.old_drive_name, drive.drive_name
            ),
        );
    }

    DriveUpdateOutcome { drive, notice }
}

pub(in crate::api) async fn update_drive_remark_service(
    coord: &SyncCoordinator,
    id: &str,
    req: DriveUpdateInput,
) -> Result<DriveUpdateOutcome, ServiceError> {
    let prepared = prepare_drive_settings_update(coord, id, req).await?;
    Ok(finalize_drive_settings_update(coord, prepared).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Database, DriveMetadataUpsert};
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::GoogleAuthType;
    use chrono::Utc;

    fn empty_update_input() -> DriveUpdateInput {
        DriveUpdateInput {
            account_id: None,
            watch_account_id: None,
            pool_id: None,
            pull_concurrency_mode: None,
            pull_concurrency: None,
            pull_stream_cap: None,
            drive_name: None,
            remark: String::new(),
            provider_type: None,
            provider_config_json: None,
        }
    }

    #[tokio::test]
    async fn update_drive_remark_service_validates_entities_and_updates_remark_and_name() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("drive_settings.db")).unwrap();
        db.upsert_account(&GoogleAccount {
            id: "acc-1".into(),
            name: "Main Acc".into(),
            email: "main@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "c".into(),
            client_secret: "s".into(),
            refresh_token: "r".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        })
        .await
        .unwrap();
        db.upsert_drive_metadata(DriveMetadataUpsert {
            drive_id: "td-1".into(),
            account_id: "acc-1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            drive_name: "Movies".into(),
            remark: "old".into(),
            is_team_drive: true,
            provider_type: CloudProviderType::GoogleDrive,
            provider_config_json: "{}".into(),
        })
        .await
        .unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled();

        assert!(matches!(
            update_drive_remark_service(&coord, "missing-drive", empty_update_input()).await,
            Err(ServiceError::NotFound(_))
        ));

        let mut bad_provider = empty_update_input();
        bad_provider.provider_type = Some(CloudProviderType::OpenList);
        assert!(matches!(
            update_drive_remark_service(&coord, "td-1", bad_provider).await,
            Err(ServiceError::BadRequest(_))
        ));

        let mut bad_acc = empty_update_input();
        bad_acc.account_id = Some("no-such-acc".into());
        assert!(matches!(
            update_drive_remark_service(&coord, "td-1", bad_acc).await,
            Err(ServiceError::BadRequest(_))
        ));

        let mut bad_watch = empty_update_input();
        bad_watch.watch_account_id = Some("no-such-watch".into());
        assert!(matches!(
            update_drive_remark_service(&coord, "td-1", bad_watch).await,
            Err(ServiceError::BadRequest(_))
        ));

        let mut bad_pool = empty_update_input();
        bad_pool.pool_id = Some("no-such-pool".into());
        assert!(matches!(
            update_drive_remark_service(&coord, "td-1", bad_pool).await,
            Err(ServiceError::BadRequest(_))
        ));

        let mut ok_req = empty_update_input();
        ok_req.drive_name = Some("Movies 4K".into());
        ok_req.remark = "updated remark".into();
        let outcome = update_drive_remark_service(&coord, "td-1", ok_req)
            .await
            .ok()
            .unwrap();
        assert_eq!(outcome.drive.drive_name, "Movies 4K");
        assert_eq!(outcome.drive.remark, "updated remark");
        assert!(outcome.notice.is_none());

        coord.shutdown_log_writer().await;
    }
}
