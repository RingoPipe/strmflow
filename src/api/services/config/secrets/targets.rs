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
