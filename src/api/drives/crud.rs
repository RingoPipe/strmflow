use super::watch::stop_cleared_watch_targets;
use super::{
    drive_internal_err, validate_drive_id, validate_drive_text, validate_optional_identifier,
    MAX_DRIVE_IDENTIFIER_CHARS, MAX_DRIVE_ID_CHARS, MAX_DRIVE_NAME_CHARS, MAX_DRIVE_REMARK_CHARS,
    MAX_PROVIDER_CONFIG_JSON_BYTES, MAX_PULL_CONCURRENCY,
};
use crate::api::config::target_origin_matches;
use crate::api::services::drives::{update_drive_remark_service, DriveUpdateInput};
use crate::api::{bad_request_err, default_true_fn, err_resp, service_err, ApiResult, ApiState};
use crate::cloud_source::SourceTestResult;
use crate::db::DriveMetadataUpsert;
use crate::models::{CloudProviderType, DriveRecord, OpenListSourceConfig};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
pub(super) struct CreateDriveReq {
    #[serde(default)]
    pub drive_id: String,
    #[serde(default)]
    pub account_id: String,
    #[serde(default)]
    pub watch_account_id: String,
    #[serde(default)]
    pub pool_id: String,
    pub drive_name: String,
    #[serde(default)]
    pub remark: String,
    #[serde(default = "default_true_fn")]
    pub is_team_drive: bool,
    #[serde(default)]
    pub provider_type: CloudProviderType,
    #[serde(default)]
    pub provider_config: Option<OpenListSourceConfig>,
    #[serde(default)]
    pub provider_config_json: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct TestDriveSourceReq {
    #[serde(default)]
    pub provider_type: CloudProviderType,
    #[serde(default)]
    pub drive_id: Option<String>,
    #[serde(default)]
    pub provider_config: Option<OpenListSourceConfig>,
    #[serde(default)]
    pub provider_config_json: Option<String>,
}

pub(super) fn resolve_openlist_config_input(
    provider_config: Option<OpenListSourceConfig>,
    provider_config_json: Option<&str>,
) -> Result<OpenListSourceConfig, String> {
    if let Some(cfg) = provider_config {
        return Ok(cfg);
    }
    if let Some(raw) = provider_config_json {
        if raw.len() > MAX_PROVIDER_CONFIG_JSON_BYTES {
            return Err("OpenList 配置 JSON 体积超出限制".to_string());
        }
        let trimmed = raw.trim();
        if !trimmed.is_empty() && trimmed != "{}" {
            return serde_json::from_str::<OpenListSourceConfig>(trimmed)
                .map_err(|e| format!("OpenList 配置 JSON 解析失败: {}", e));
        }
    }
    Ok(OpenListSourceConfig::default())
}

fn validate_pull_concurrency_mode(
    raw: Option<String>,
) -> Result<Option<String>, (StatusCode, Json<serde_json::Value>)> {
    match raw {
        Some(mode) => {
            let trimmed = mode.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if trimmed.eq_ignore_ascii_case("auto") {
                Ok(Some("auto".to_string()))
            } else if trimmed.eq_ignore_ascii_case("manual") {
                Ok(Some("manual".to_string()))
            } else {
                Err(bad_request_err("拉树并发模式仅支持 auto 或 manual"))
            }
        }
        None => Ok(None),
    }
}

pub(super) async fn list_drives(State(st): State<ApiState>) -> ApiResult<Vec<DriveRecord>> {
    let drives = st
        .coord
        .db
        .list_drives()
        .await
        .map_err(drive_internal_err)?;
    Ok(Json(
        drives.into_iter().map(|d| d.redacted_for_api()).collect(),
    ))
}

pub(super) async fn test_drive_source(
    State(st): State<ApiState>,
    Json(req): Json<TestDriveSourceReq>,
) -> ApiResult<SourceTestResult> {
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法测试网盘连接",
        ));
    }
    let validated_drive_id = match req.drive_id.as_deref() {
        Some(raw) => {
            let trimmed = validate_optional_identifier(raw, MAX_DRIVE_ID_CHARS, "网盘 ID")?;
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        None => None,
    };
    match req.provider_type {
        CloudProviderType::OpenList => {
            let incoming = resolve_openlist_config_input(
                req.provider_config,
                req.provider_config_json.as_deref(),
            )
            .map_err(bad_request_err)?;
            let existing_cfg = if let Some(did) = validated_drive_id.as_deref() {
                match st.coord.db.get_drive(did).await {
                    Ok(opt) => opt
                        .filter(|d| d.is_openlist())
                        .and_then(|d| d.parse_openlist_config().ok())
                        .filter(|prev| target_origin_matches(&incoming.host, &prev.host)),
                    Err(err) => {
                        tracing::warn!(
                            drive_id = %did,
                            error = %err,
                            "Failed to load existing OpenList drive config while testing source"
                        );
                        None
                    }
                }
            } else {
                None
            };
            let merged = incoming.merge_preserving_secrets(existing_cfg.as_ref());
            let result = st
                .coord
                .openlist_provider()
                .test_connection_config(&merged)
                .await
                .map_err(bad_request_err)?;
            Ok(Json(result))
        }
        CloudProviderType::GoogleDrive => Ok(Json(SourceTestResult {
            ok: true,
            provider_type: CloudProviderType::GoogleDrive,
            version: "v3".to_string(),
            root_path: validated_drive_id.unwrap_or_default(),
            sample_entries: 0,
            message: "Google Drive 源请通过账号页验证 OAuth/SA 凭证".to_string(),
        })),
    }
}

pub(super) async fn upsert_drive(
    State(st): State<ApiState>,
    Json(req): Json<CreateDriveReq>,
) -> ApiResult<DriveRecord> {
    let drive_name =
        validate_drive_text(&req.drive_name, MAX_DRIVE_NAME_CHARS, true, "网盘名称")?.to_string();
    if drive_name.is_empty() {
        return Err(bad_request_err("请填写网盘名称"));
    }
    let remark =
        validate_drive_text(&req.remark, MAX_DRIVE_REMARK_CHARS, false, "网盘备注")?.to_string();
    let mut drive_id =
        validate_optional_identifier(&req.drive_id, MAX_DRIVE_ID_CHARS, "网盘 ID")?.to_string();
    let account_id =
        validate_optional_identifier(&req.account_id, MAX_DRIVE_IDENTIFIER_CHARS, "账号 ID")?
            .to_string();
    let watch_account_id = validate_optional_identifier(
        &req.watch_account_id,
        MAX_DRIVE_IDENTIFIER_CHARS,
        "通知账号 ID",
    )?
    .to_string();
    let pool_id =
        validate_optional_identifier(&req.pool_id, MAX_DRIVE_IDENTIFIER_CHARS, "号池 ID")?
            .to_string();
    let mut is_team_drive = req.is_team_drive;
    let existing_drive = if !drive_id.is_empty() {
        st.coord
            .db
            .get_drive(&drive_id)
            .await
            .map_err(drive_internal_err)?
    } else {
        None
    };
    if let Some(ref existing) = existing_drive {
        if existing.provider_type != req.provider_type {
            return Err(bad_request_err(
                "不支持修改已有网盘的源类型，请删除后重新创建",
            ));
        }
    }
    let provider_config_json = match req.provider_type {
        CloudProviderType::OpenList => {
            if drive_id.is_empty() {
                drive_id = format!("ol-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
            }
            is_team_drive = false;
            let incoming = resolve_openlist_config_input(
                req.provider_config,
                req.provider_config_json.as_deref(),
            )
            .map_err(bad_request_err)?;
            let existing_cfg = existing_drive
                .as_ref()
                .filter(|d| d.is_openlist())
                .and_then(|d| d.parse_openlist_config().ok())
                .filter(|prev| target_origin_matches(&incoming.host, &prev.host));
            let merged = incoming.merge_preserving_secrets(existing_cfg.as_ref());
            if merged.host.is_empty() {
                return Err(bad_request_err("请填写 OpenList / Alist 服务地址"));
            }
            st.coord
                .dispatcher
                .validate_openlist_url(&merged.host)
                .map_err(|e| bad_request_err(format!("OpenList 服务地址校验失败: {}", e)))?;
            serde_json::to_string(&merged).map_err(drive_internal_err)?
        }
        CloudProviderType::GoogleDrive => {
            if drive_id.is_empty() || account_id.is_empty() {
                return Err((
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({ "error": "Google Drive 网盘必须提供 drive_id 和 account_id" })),
                ));
            }
            "{}".to_string()
        }
    };

    let rec = st
        .coord
        .db
        .upsert_drive_metadata(DriveMetadataUpsert {
            drive_id,
            account_id,
            watch_account_id,
            pool_id,
            drive_name,
            remark,
            is_team_drive,
            provider_type: req.provider_type,
            provider_config_json,
        })
        .await
        .map_err(drive_internal_err)?;
    Ok(Json(rec.redacted_for_api()))
}

#[derive(Deserialize)]
pub(super) struct UpdateDriveRemarkReq {
    pub account_id: Option<String>,
    pub watch_account_id: Option<String>,
    pub pool_id: Option<String>,
    pub pull_concurrency_mode: Option<String>,
    pub pull_concurrency: Option<usize>,
    pub pull_stream_cap: Option<usize>,
    pub drive_name: Option<String>,
    #[serde(default)]
    pub remark: String,
    #[serde(default)]
    pub provider_type: Option<CloudProviderType>,
    #[serde(default)]
    pub provider_config: Option<OpenListSourceConfig>,
    #[serde(default)]
    pub provider_config_json: Option<String>,
}

struct ValidatedDriveUpdateFields {
    drive_name: Option<String>,
    pull_concurrency_mode: Option<String>,
    remark: String,
}

fn validate_update_drive_fields(
    req: &UpdateDriveRemarkReq,
) -> Result<ValidatedDriveUpdateFields, (StatusCode, Json<serde_json::Value>)> {
    if let Some(ref acc_id) = req.account_id {
        validate_optional_identifier(acc_id, MAX_DRIVE_IDENTIFIER_CHARS, "账号 ID")?;
    }
    if let Some(ref watch_acc_id) = req.watch_account_id {
        validate_optional_identifier(watch_acc_id, MAX_DRIVE_IDENTIFIER_CHARS, "通知账号 ID")?;
    }
    if let Some(ref pool_id) = req.pool_id {
        validate_optional_identifier(pool_id, MAX_DRIVE_IDENTIFIER_CHARS, "号池 ID")?;
    }
    let drive_name = match req.drive_name.as_deref() {
        Some(raw) => {
            let trimmed = validate_drive_text(raw, MAX_DRIVE_NAME_CHARS, true, "网盘名称")?;
            if trimmed.is_empty() {
                return Err(bad_request_err("网盘名称不能为空"));
            }
            Some(trimmed.to_string())
        }
        None => None,
    };
    let remark =
        validate_drive_text(&req.remark, MAX_DRIVE_REMARK_CHARS, false, "网盘备注")?.to_string();
    let pull_concurrency_mode = validate_pull_concurrency_mode(req.pull_concurrency_mode.clone())?;
    Ok(ValidatedDriveUpdateFields {
        drive_name,
        pull_concurrency_mode,
        remark,
    })
}

pub(super) async fn update_drive_remark(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateDriveRemarkReq>,
) -> ApiResult<serde_json::Value> {
    let drive_id = validate_drive_id(&id)?;
    let validated = validate_update_drive_fields(&req)?;
    let (drive_name, pull_concurrency_mode, remark) = (
        validated.drive_name,
        validated.pull_concurrency_mode,
        validated.remark,
    );
    let existing_drive = st
        .coord
        .db
        .get_drive(drive_id)
        .await
        .map_err(drive_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    if let Some(req_pt) = req.provider_type {
        if req_pt != existing_drive.provider_type {
            return Err(bad_request_err(
                "不支持修改已有网盘的源类型，请删除后重新创建",
            ));
        }
    }

    let resolved_provider_config_json = if existing_drive.is_openlist()
        && (req.provider_config.is_some() || req.provider_config_json.is_some())
    {
        let incoming =
            resolve_openlist_config_input(req.provider_config, req.provider_config_json.as_deref())
                .map_err(bad_request_err)?;
        let existing_cfg = existing_drive
            .parse_openlist_config()
            .ok()
            .filter(|prev| target_origin_matches(&incoming.host, &prev.host));
        let merged = incoming.merge_preserving_secrets(existing_cfg.as_ref());
        if merged.host.is_empty() {
            return Err(bad_request_err("请填写 OpenList / Alist 服务地址"));
        }
        st.coord
            .dispatcher
            .validate_openlist_url(&merged.host)
            .map_err(|e| bad_request_err(format!("OpenList 服务地址校验失败: {}", e)))?;
        Some(serde_json::to_string(&merged).map_err(drive_internal_err)?)
    } else {
        None
    };

    let outcome = update_drive_remark_service(
        &st.coord,
        drive_id,
        DriveUpdateInput {
            account_id: req.account_id,
            watch_account_id: req.watch_account_id,
            pool_id: req.pool_id,
            pull_concurrency_mode,
            pull_concurrency: req.pull_concurrency.map(|c| c.min(MAX_PULL_CONCURRENCY)),
            pull_stream_cap: req.pull_stream_cap.map(|c| c.min(MAX_PULL_CONCURRENCY)),
            drive_name,
            remark,
            provider_type: req.provider_type,
            provider_config_json: resolved_provider_config_json,
        },
    )
    .await
    .map_err(service_err)?;

    Ok(Json(json!({
        "drive": outcome.drive.redacted_for_api(),
        "notice": outcome.notice
    })))
}

pub(super) async fn delete_drive(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let drive_id = validate_drive_id(&id)?;
    let outcome = st
        .coord
        .db
        .delete_drive(drive_id)
        .await
        .map_err(drive_internal_err)?;
    crate::engine::clear_watch_renewal_throttle(&st.coord, drive_id);
    st.coord.clear_watch_health(drive_id);
    if let Some(target) = outcome.cleared_watch {
        stop_cleared_watch_targets(&st.coord, &[target]).await;
    }
    let drive_label = outcome.drive_name.as_deref().unwrap_or(drive_id);
    if !outcome.deleted_task_names.is_empty() {
        st.coord.emit_log(
            "WARN",
            "Drive",
            format!(
                "已移除网盘 '{}' ({})，同时级联删除 {} 个绑定同步任务: {}",
                drive_label,
                drive_id,
                outcome.deleted_task_names.len(),
                outcome.deleted_task_names.join("、")
            ),
        );
    } else if outcome.drive_name.is_some() {
        st.coord.emit_log(
            "INFO",
            "Drive",
            format!("已移除网盘 '{}' ({})", drive_label, drive_id),
        );
    }
    Ok(Json(json!({
        "ok": true,
        "deleted_task_count": outcome.deleted_task_names.len(),
        "deleted_task_names": outcome.deleted_task_names,
    })))
}
