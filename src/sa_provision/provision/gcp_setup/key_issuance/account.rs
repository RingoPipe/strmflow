use crate::gdrive::ParsedServiceAccountJson;
use crate::models::{GoogleAccount, GoogleAuthType, SaProvisionRunReq};
use crate::sa_provision::SaProvisionService;
use chrono::Utc;
use uuid::Uuid;

impl SaProvisionService {
    pub(super) fn build_provisioned_sa_account(
        req: &SaProvisionRunReq,
        project_id: &str,
        sa_id: &str,
        parsed: &ParsedServiceAccountJson,
    ) -> GoogleAccount {
        GoogleAccount {
            id: format!("sa-{}", Uuid::new_v4().simple()),
            name: format!("SA · {} ({})", sa_id, project_id),
            email: parsed.client_email.trim().to_string(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: parsed.client_id.trim().to_string(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: parsed.private_key.trim().to_string(),
            sa_project_id: if parsed.project_id.trim().is_empty() {
                project_id.to_string()
            } else {
                parsed.project_id.trim().to_string()
            },
            sa_token_uri: parsed.token_uri.trim().to_string(),
            oauth_scopes: String::new(),
            qps_limit: req.qps_limit.filter(|q| q.is_finite() && *q > 0.0),
            enabled: true,
            read_only_lock: req.read_only_lock,
            created_at: Utc::now(),
        }
    }
}
