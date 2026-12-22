use super::super::{bad_request_service_err, internal_service_err, ServiceError};
use crate::db::DriveMetadataUpsert;
use crate::engine::SyncCoordinator;
use crate::models::*;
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

fn parse_rclone_conf_sections(raw: &str) -> Vec<(String, HashMap<String, String>)> {
    let mut sections: Vec<(String, HashMap<String, String>)> = Vec::new();
    let mut cur_name = String::new();
    let mut cur_map: HashMap<String, String> = HashMap::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if !cur_name.is_empty() {
                sections.push((cur_name.clone(), cur_map.clone()));
                cur_map.clear();
            }
            cur_name = trimmed[1..trimmed.len() - 1].trim().to_string();
        } else if let Some((k, v)) = trimmed.split_once('=') {
            cur_map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    if !cur_name.is_empty() {
        sections.push((cur_name, cur_map));
    }
    sections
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

pub(in crate::api) struct ImportServiceAccountsInput {
    pub sa_json_text: String,
    pub name_prefix: String,
    pub read_only_lock: bool,
    pub qps_limit: Option<f64>,
    pub pool_id: String,
    pub new_pool_name: String,
}

pub(in crate::api) struct ImportServiceAccountsOutcome {
    pub created: usize,
    pub updated: usize,
    pub account_ids: Vec<String>,
    pub pool_id: Option<String>,
}

fn build_sa_import_items(
    parsed: &[crate::gdrive::ParsedServiceAccountJson],
    prefix: &str,
    qps_limit: Option<f64>,
    read_only_lock: bool,
) -> Vec<crate::db::ServiceAccountImportItem> {
    parsed
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let email = item.client_email.trim().to_string();
            let default_label = if !prefix.is_empty() {
                format!("{} #{}", prefix, idx + 1)
            } else if !item.project_id.trim().is_empty() {
                let short = email.split('@').next().unwrap_or("sa");
                format!("SA · {} ({})", short, item.project_id.trim())
            } else {
                format!("SA · {}", email.split('@').next().unwrap_or("account"))
            };
            crate::db::ServiceAccountImportItem {
                email,
                default_label,
                client_id: item.client_id.trim().to_string(),
                sa_private_key: item.private_key.trim().to_string(),
                sa_project_id: item.project_id.trim().to_string(),
                sa_token_uri: item.token_uri.trim().to_string(),
                qps_limit,
                read_only_lock,
            }
        })
        .collect()
}

async fn validate_sa_private_keys_blocking(
    items: Vec<crate::db::ServiceAccountImportItem>,
) -> Result<(), ServiceError> {
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let now_ts = Utc::now().timestamp();
        for item in &items {
            let dry_acc = GoogleAccount {
                id: String::new(),
                name: String::new(),
                email: item.email.clone(),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: item.client_id.clone(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: item.sa_private_key.clone(),
                sa_project_id: item.sa_project_id.clone(),
                sa_token_uri: item.sa_token_uri.clone(),
                oauth_scopes: String::new(),
                qps_limit: item.qps_limit,
                enabled: true,
                read_only_lock: item.read_only_lock,
                created_at: Utc::now(),
            };
            crate::gdrive::sign_service_account_jwt(&dry_acc, now_ts)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| internal_service_err(format!("Service Account 密钥校验任务失败: {}", e)))?
    .map_err(bad_request_service_err)
}

pub(in crate::api) async fn import_service_accounts_service(
    coord: &SyncCoordinator,
    input: ImportServiceAccountsInput,
) -> Result<ImportServiceAccountsOutcome, ServiceError> {
    let parsed = crate::gdrive::parse_service_account_jsons(&input.sa_json_text)
        .map_err(bad_request_service_err)?;
    for item in &parsed {
        crate::models::validate_google_token_uri(&item.token_uri)
            .map_err(ServiceError::BadRequest)?;
    }

    let prefix = input.name_prefix.trim();
    let qps_limit = input.qps_limit.filter(|q| *q > 0.0);
    let items = build_sa_import_items(&parsed, prefix, qps_limit, input.read_only_lock);

    // Validate every PKCS#8 private key on the blocking pool before writing anything to SQLite.
    validate_sa_private_keys_blocking(items.clone()).await?;

    let pool_id = input.pool_id.trim().to_string();
    let new_pool_name = input.new_pool_name.trim().to_string();
    let (created, updated, account_ids, attached_pool_id) = coord
        .db
        .run_blocking_write(move |db| {
            db.import_service_accounts_tx(&items, &pool_id, &new_pool_name)
        })
        .await
        .map_err(internal_service_err)?;

    for aid in &account_ids {
        coord.gdrive.invalidate_account_cache(aid);
    }

    coord.emit_log(
        "SUCCESS",
        "Account",
        format!(
            "批量导入 Service Account 完成：新增 {}，更新 {}",
            created, updated
        ),
    );
    Ok(ImportServiceAccountsOutcome {
        created,
        updated,
        account_ids,
        pool_id: attached_pool_id,
    })
}
