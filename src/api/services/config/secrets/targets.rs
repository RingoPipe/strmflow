use crate::api::config::{merge_preserved_headers, target_origin_matches};
use crate::models::{AlistTarget, EmbyServerConfig, OutboundWebhookConfig, RcloneTarget};

pub(in super::super) fn preserve_emby_server_secrets(
    incoming: &mut [EmbyServerConfig],
    existing: &[EmbyServerConfig],
) {
    for srv in incoming {
        if srv.api_key.trim().is_empty() {
            if let Some(prev) = existing.iter().find(|e| e.id == srv.id) {
                if target_origin_matches(&srv.host, &prev.host) {
                    srv.api_key = prev.api_key.clone();
                }
            }
        }
    }
}

pub(in super::super) fn preserve_rclone_target_secrets(
    incoming: &mut [RcloneTarget],
    existing: &[RcloneTarget],
) {
    for rc in incoming {
        if rc.clear_password {
            rc.password.clear();
        } else if rc.password.trim().is_empty() {
            if let Some(prev) = existing.iter().find(|e| e.id == rc.id) {
                if target_origin_matches(&rc.host, &prev.host) {
                    rc.password = prev.password.clone();
                }
            }
        }
        rc.clear_password = false;
    }
}

pub(in super::super) fn preserve_alist_target_secrets(
    incoming: &mut [AlistTarget],
    existing: &[AlistTarget],
) {
    for al in incoming {
        if al.token.trim().is_empty() {
            if let Some(prev) = existing.iter().find(|e| e.id == al.id) {
                if target_origin_matches(&al.host, &prev.host) {
                    al.token = prev.token.clone();
                }
            }
        }
    }
}

pub(in super::super) fn preserve_outbound_webhook_secrets(
    incoming: &mut [OutboundWebhookConfig],
    existing: &[OutboundWebhookConfig],
) {
    for wh in incoming {
        if wh.clear_secret {
            wh.secret.clear();
        }
        if let Some(prev) = existing.iter().find(|e| e.id == wh.id) {
            if target_origin_matches(&wh.url, &prev.url) {
                if !wh.clear_secret && wh.secret.trim().is_empty() {
                    wh.secret = prev.secret.clone();
                }
                merge_preserved_headers(&mut wh.headers, &prev.headers);
            }
        }
        wh.clear_secret = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MediaServerType, WebhookFormat};
    use std::collections::HashMap;

    fn make_emby(id: &str, host: &str, api_key: &str) -> EmbyServerConfig {
        EmbyServerConfig {
            id: id.into(),
            name: id.into(),
            server_type: MediaServerType::Emby,
            enabled: true,
            host: host.into(),
            public_host: String::new(),
            api_key: api_key.into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: Vec::new(),
        }
    }

    fn make_rclone(id: &str, host: &str, password: &str, clear_password: bool) -> RcloneTarget {
        RcloneTarget {
            id: id.into(),
            name: id.into(),
            enabled: true,
            host: host.into(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: password.into(),
            clear_password,
            timeout_seconds: 60,
            wait_sync: true,
            mappings: Vec::new(),
            regex_mappings: Vec::new(),
        }
    }

    fn make_alist(id: &str, host: &str, token: &str) -> AlistTarget {
        AlistTarget {
            id: id.into(),
            name: id.into(),
            enabled: true,
            host: host.into(),
            token: token.into(),
            timeout_seconds: 60,
            mappings: Vec::new(),
            regex_mappings: Vec::new(),
        }
    }

    fn make_webhook(
        id: &str,
        url: &str,
        secret: &str,
        clear_secret: bool,
        headers: HashMap<String, String>,
    ) -> OutboundWebhookConfig {
        OutboundWebhookConfig {
            id: id.into(),
            name: id.into(),
            enabled: true,
            url: url.into(),
            timeout_seconds: 60,
            secret: secret.into(),
            clear_secret,
            format: WebhookFormat::default(),
            notify_unmatched: true,
            expand_folder_delete: false,
            headers,
            custom_body_template: String::new(),
            path_mappings: Vec::new(),
            regex_mappings: Vec::new(),
        }
    }

    #[test]
    fn preserve_target_secrets_respects_origin_match_and_clear_flags() {
        let existing_emby = vec![make_emby("e1", "http://emby.local:8096", "emby-secret")];
        let mut inc_emby = vec![
            make_emby("e1", "http://emby.local:8096/emby", ""),
            make_emby("e1", "http://other.local:8096", ""),
        ];
        preserve_emby_server_secrets(&mut inc_emby, &existing_emby);
        assert_eq!(inc_emby[0].api_key, "emby-secret");
        assert!(inc_emby[1].api_key.is_empty());

        let existing_rc = vec![make_rclone("r1", "http://rc.local:5572", "rc-pw", false)];
        let mut inc_rc = vec![
            make_rclone("r1", "http://rc.local:5572", "", false),
            make_rclone("r1", "http://rc.local:5572", "ignored", true),
        ];
        preserve_rclone_target_secrets(&mut inc_rc, &existing_rc);
        assert_eq!(inc_rc[0].password, "rc-pw");
        assert!(inc_rc[1].password.is_empty());
        assert!(!inc_rc[1].clear_password);

        let existing_al = vec![make_alist("a1", "https://alist.local", "al-tok")];
        let mut inc_al = vec![make_alist("a1", "https://alist.local/dav", "")];
        preserve_alist_target_secrets(&mut inc_al, &existing_al);
        assert_eq!(inc_al[0].token, "al-tok");

        let existing_wh = vec![make_webhook(
            "w1",
            "https://hooks.local/events",
            "wh-sec",
            false,
            HashMap::from([("Authorization".to_string(), "Bearer real".to_string())]),
        )];
        let mut inc_wh = vec![
            make_webhook(
                "w1",
                "https://hooks.local/v2",
                "",
                false,
                HashMap::from([("Authorization".to_string(), "***".to_string())]),
            ),
            make_webhook(
                "w1",
                "https://hooks.local/v2",
                "stale",
                true,
                HashMap::new(),
            ),
        ];
        preserve_outbound_webhook_secrets(&mut inc_wh, &existing_wh);
        assert_eq!(inc_wh[0].secret, "wh-sec");
        assert!(inc_wh[1].secret.is_empty());
        assert!(!inc_wh[1].clear_secret);
    }
}
