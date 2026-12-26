mod concurrency;
mod download_local;
mod download_remote;
mod upload;

use crate::models::{CloudNode, GoogleAccount, GoogleAuthType};

pub(super) fn sample_node(id: &str, name: &str) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: "drv_test".to_string(),
        parent_id: "parent_1".to_string(),
        name: name.to_string(),
        mime_type: "application/xml".to_string(),
        is_dir: false,
        size: 12,
        md5_checksum: String::new(),
        modified_time: 100,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    }
}

pub(super) fn test_google_account(id: &str) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: true,
        created_at: chrono::Utc::now(),
    }
}
