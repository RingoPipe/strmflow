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

const MAX_IMPORT_RCLONE_SECTIONS: usize = 500;

pub(in crate::api) async fn import_rclone_conf_service(
    coord: &SyncCoordinator,
    input: ImportRcloneConfInput,
) -> Result<ImportRcloneConfOutcome, ServiceError> {
    if coord.is_shutting_down() {
        return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
    }
    let sections = parse_rclone_conf_sections(&input.rclone_conf);
    if sections.is_empty() {
        return Err(ServiceError::BadRequest(
            "未解析到有效的 [remote] 配置段".to_string(),
        ));
    }
    if sections.len() > MAX_IMPORT_RCLONE_SECTIONS {
        return Err(ServiceError::BadRequest(format!(
            "单次最多解析 {} 个 rclone 配置段",
            MAX_IMPORT_RCLONE_SECTIONS
        )));
    }

    let mut accounts_added = 0usize;
    let mut drives_added = 0usize;
    let mut reuse_by_refresh: HashMap<String, String> = HashMap::new();

    for (sec_name, kv) in sections {
        if coord.is_shutting_down() {
            return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
        }
        let cid = kv.get("client_id").cloned().unwrap_or_default();
        let csec = kv.get("client_secret").cloned().unwrap_or_default();
        let tok_raw = kv.get("token").cloned().unwrap_or_default();
        if cid.is_empty() || csec.is_empty() || tok_raw.is_empty() {
            continue;
        }
        let Ok(tok_json) = serde_json::from_str::<serde_json::Value>(&tok_raw) else {
            continue;
        };
        let Some(rt) = tok_json
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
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
            if let Some(td) = kv
                .get("team_drive")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                coord
                    .db
                    .upsert_drive_metadata(DriveMetadataUpsert {
                        drive_id: td.to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;

    #[tokio::test]
    async fn import_rclone_conf_service_rejects_empty_and_deduplicates_refresh_tokens() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("rclone_import.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 100.0).unwrap();
        // Point token endpoint at an unused loopback port so OAuth email lookup fails fast locally.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let unused_addr = listener.local_addr().unwrap();
        drop(listener);
        gdrive.set_test_token_uri_override(format!("http://{}/token", unused_addr));

        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap())
            .with_disk_logging_disabled();

        let empty_res = import_rclone_conf_service(
            &coord,
            ImportRcloneConfInput {
                rclone_conf: "# no sections".into(),
                read_only_lock: true,
                auto_add_team_drives: true,
            },
        )
        .await;
        assert!(matches!(empty_res, Err(ServiceError::BadRequest(_))));

        let conf = r#"
[incomplete]
client_id = cid-only

[bad-json]
client_id = c1
client_secret = s1
token = not-json

[no-rt]
client_id = c1
client_secret = s1
token = {"access_token":"only-access"}

[blank-rt]
client_id = c1
client_secret = s1
token = {"refresh_token":"   "}

[movies]
client_id = cid-shared
client_secret = csec-shared
token = {"refresh_token":"rt-shared"}
team_drive = td-movies

[shows]
client_id = cid-shared
client_secret = csec-shared
token = {"refresh_token":"rt-shared"}
team_drive = td-shows
"#;
        let outcome = import_rclone_conf_service(
            &coord,
            ImportRcloneConfInput {
                rclone_conf: conf.into(),
                read_only_lock: false,
                auto_add_team_drives: true,
            },
        )
        .await
        .ok()
        .unwrap();
        assert_eq!(outcome.accounts_added, 1);
        assert_eq!(outcome.drives_added, 2);

        let accounts = db.list_accounts().await.unwrap();
        assert_eq!(accounts.len(), 1);
        assert!(!accounts[0].read_only_lock);
        let drives = db.list_drives().await.unwrap();
        assert_eq!(drives.len(), 2);
        assert!(drives.iter().all(|d| d.account_id == accounts[0].id));

        coord.shutdown_log_writer().await;
    }
}
