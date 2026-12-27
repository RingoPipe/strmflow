use super::super::sanitize_upstream_error_snippet;
use crate::api::services::{internal_service_err, ServiceError};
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
    shutdown_rx: Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<Vec<crate::db::ServiceAccountImportItem>, ServiceError> {
    tokio::task::spawn_blocking(
        move || -> Result<Vec<crate::db::ServiceAccountImportItem>, ServiceError> {
            let now_ts = Utc::now().timestamp();
            for item in &items {
                if shutdown_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
                    return Err(ServiceError::ServiceUnavailable("服务正在关闭".to_string()));
                }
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
                crate::gdrive::sign_service_account_jwt(&dry_acc, now_ts).map_err(|e| {
                    ServiceError::BadRequest(sanitize_upstream_error_snippet(&e.to_string()))
                })?;
            }
            Ok(items)
        },
    )
    .await
    .map_err(|e| internal_service_err(format!("Service Account 密钥校验任务失败: {}", e)))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed_sa(
        email: &str,
        project_id: &str,
        private_key: &str,
    ) -> crate::gdrive::ParsedServiceAccountJson {
        crate::gdrive::ParsedServiceAccountJson {
            client_email: email.into(),
            client_id: " cid-1 ".into(),
            private_key: private_key.into(),
            project_id: project_id.into(),
            token_uri: " https://oauth2.googleapis.com/token ".into(),
        }
    }

    #[test]
    fn build_sa_import_items_formats_labels_and_trims_fields() {
        let parsed = vec![
            parsed_sa(" alpha@proj.iam.gserviceaccount.com ", " proj-a ", " PEM1 "),
            parsed_sa("beta@proj.iam.gserviceaccount.com", "   ", "PEM2"),
        ];

        let with_prefix = build_sa_import_items(&parsed, "Batch", Some(5.0), false);
        assert_eq!(with_prefix.len(), 2);
        assert_eq!(with_prefix[0].default_label, "Batch #1");
        assert_eq!(with_prefix[1].default_label, "Batch #2");
        assert_eq!(with_prefix[0].email, "alpha@proj.iam.gserviceaccount.com");
        assert_eq!(with_prefix[0].client_id, "cid-1");
        assert_eq!(with_prefix[0].sa_private_key, "PEM1");
        assert_eq!(with_prefix[0].sa_project_id, "proj-a");
        assert_eq!(
            with_prefix[0].sa_token_uri,
            "https://oauth2.googleapis.com/token"
        );
        assert_eq!(with_prefix[0].qps_limit, Some(5.0));
        assert!(!with_prefix[0].read_only_lock);

        let without_prefix = build_sa_import_items(&parsed, "", None, true);
        assert_eq!(without_prefix[0].default_label, "SA · alpha (proj-a)");
        assert_eq!(without_prefix[1].default_label, "SA · beta");
        assert!(without_prefix[1].read_only_lock);
    }

    #[tokio::test]
    async fn validate_sa_private_keys_blocking_accepts_valid_and_rejects_invalid_pem() {
        let valid_pem = crate::gdrive::test_sa_private_key_pem();
        let valid_items = build_sa_import_items(
            &[parsed_sa(
                "ok@proj.iam.gserviceaccount.com",
                "proj",
                valid_pem,
            )],
            "",
            None,
            true,
        );
        assert!(validate_sa_private_keys_blocking(valid_items, None)
            .await
            .is_ok());

        let invalid_items = build_sa_import_items(
            &[parsed_sa(
                "bad@proj.iam.gserviceaccount.com",
                "proj",
                "not-a-valid-pem",
            )],
            "",
            None,
            true,
        );
        assert!(matches!(
            validate_sa_private_keys_blocking(invalid_items, None).await,
            Err(ServiceError::BadRequest(_))
        ));
    }
}
