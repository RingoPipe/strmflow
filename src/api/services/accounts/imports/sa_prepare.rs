use crate::api::services::{bad_request_service_err, internal_service_err, ServiceError};
use crate::models::{GoogleAccount, GoogleAuthType};
use chrono::Utc;

pub(super) fn build_sa_import_items(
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

pub(super) async fn validate_sa_private_keys_blocking(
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
