use super::rclone_parser::parse_rclone_conf_sections;
use crate::api::services::{internal_service_err, ServiceError};
use crate::db::DriveMetadataUpsert;
use crate::engine::SyncCoordinator;
use crate::models::{GoogleAccount, GoogleAuthType};
use chrono::Utc;
use std::collections::HashMap;
use uuid::Uuid;

pub(in crate::api) struct ImportRcloneConfInput {
    pub rclone_conf: String,
    pub read_only_lock: bool,
    pub auto_add_team_drives: bool,
}

pub(in crate::api) struct ImportRcloneConfOutcome {
    pub accounts_added: usize,
    pub drives_added: usize,
}

pub(in crate::api) async fn import_rclone_conf_service(
    coord: &SyncCoordinator,
    input: ImportRcloneConfInput,
) -> Result<ImportRcloneConfOutcome, ServiceError> {
    let sections = parse_rclone_conf_sections(&input.rclone_conf);
    if sections.is_empty() {
        return Err(ServiceError::BadRequest(
            "未解析到有效的 [remote] 配置段".to_string(),
        ));
    }

    let mut accounts_added = 0usize;
    let mut drives_added = 0usize;
    let mut reuse_by_refresh: HashMap<String, String> = HashMap::new();

    for (sec_name, kv) in sections {
        let cid = kv.get("client_id").cloned().unwrap_or_default();
        let csec = kv.get("client_secret").cloned().unwrap_or_default();
        let tok_raw = kv.get("token").cloned().unwrap_or_default();
        if cid.is_empty() || csec.is_empty() || tok_raw.is_empty() {
            continue;
        }
        let Ok(tok_json) = serde_json::from_str::<serde_json::Value>(&tok_raw) else {
            continue;
        };
        let Some(rt) = tok_json.get("refresh_token").and_then(|v| v.as_str()) else {
            continue;
        };

        let acc_id = if let Some(existing_id) = reuse_by_refresh.get(rt) {
            existing_id.clone()
        } else {
            let mut acc = GoogleAccount {
                id: Uuid::new_v4().to_string(),
                name: format!("Rclone导入 ({})", sec_name),
                email: String::new(),
                auth_type: GoogleAuthType::OAuth,
                client_id: cid,
                client_secret: csec,
                refresh_token: rt.to_string(),
                sa_private_key: String::new(),
                sa_project_id: String::new(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: input.read_only_lock,
                created_at: Utc::now(),
            };
            if let Ok(email) = coord.gdrive.auth().fetch_account_email(&acc).await {
                acc.email = email;
            }
            coord
                .db
                .upsert_account(&acc)
                .await
                .map_err(internal_service_err)?;
            reuse_by_refresh.insert(rt.to_string(), acc.id.clone());
            accounts_added += 1;
            acc.id
        };

        if input.auto_add_team_drives {
            if let Some(td) = kv.get("team_drive").filter(|s| !s.is_empty()) {
                coord
                    .db
                    .upsert_drive_metadata(DriveMetadataUpsert {
                        drive_id: td.clone(),
                        account_id: acc_id,
                        watch_account_id: String::new(),
                        pool_id: String::new(),
                        drive_name: sec_name.clone(),
                        remark: format!("来自 rclone [{}]", sec_name),
                        is_team_drive: true,
                        provider_type: crate::models::CloudProviderType::GoogleDrive,
                        provider_config_json: "{}".to_string(),
                    })
                    .await
                    .map_err(internal_service_err)?;
                drives_added += 1;
            }
        }
    }

    Ok(ImportRcloneConfOutcome {
        accounts_added,
        drives_added,
    })
}
