use super::super::template::{render_template, UpstreamContext};
use super::NodeExecOutput;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use serde_json::Value;

pub(crate) async fn exec_rclone_refresh(
    coord: &SyncCoordinator,
    cfg: &Value,
) -> Result<NodeExecOutput> {
    let cfg_app = coord.db.load_config()?;
    let path = cfg
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let logs = if path.is_empty() {
        let mut results = Vec::new();
        for rc in cfg_app.rclone_targets.iter().filter(|r| r.enabled) {
            match coord
                .dispatcher
                .test_or_full_refresh_rclone(rc, true)
                .await
            {
                Ok(m) => results.push(m),
                Err(e) => results.push(format!("Rclone [{}] 失败: {}", rc.name, e)),
            }
        }
        results
    } else {
        let hints = vec![RcloneRefreshHint {
            path,
            is_dir: true,
            is_deleted: false,
        }];
        coord
            .dispatcher
            .notify_rclone(
                &cfg_app.rclone_shared_mappings,
                &cfg_app.rclone_targets,
                &hints,
                true,
            )
            .await
    };

    let summary = if logs.is_empty() {
        "未配置已启用的 Rclone 目标".to_string()
    } else {
        logs.join("；")
    };
    Ok(NodeExecOutput::with_summary(summary))
}

pub(crate) async fn exec_emby_refresh(
    coord: &SyncCoordinator,
    cfg: &Value,
) -> Result<NodeExecOutput> {
    let cfg_app = coord.db.load_config()?;
    let server_id = cfg
        .get("server_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let target_path = cfg
        .get("target_path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let replace_meta = cfg
        .get("replace_all_metadata")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let replace_img = cfg
        .get("replace_all_images")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if target_path.is_empty() {
        bail!("未配置 Emby 刷新目标路径");
    }
    let server_filter = if server_id.is_empty() {
        None
    } else {
        Some(server_id)
    };
    let out = coord
        .dispatcher
        .manual_force_refresh_emby(
            &cfg_app.emby_servers,
            server_filter,
            target_path,
            replace_meta,
            replace_img,
        )
        .await?;
    Ok(NodeExecOutput::with_summary(out.join("；")))
}

pub(crate) async fn exec_notify_message(
    coord: &SyncCoordinator,
    wf_name: &str,
    trigger_source: &str,
    cfg: &Value,
    ctx: &UpstreamContext,
) -> Result<NodeExecOutput> {
    let cfg_app = coord.db.load_config()?;
    let raw_title = cfg
        .get("title")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("StrmFlow 工作流通知：{{workflow_name}}");
    let raw_body = cfg
        .get("body")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("工作流「{{workflow_name}}」执行摘要：{{summary}}");
    let title = render_template(raw_title, wf_name, trigger_source, ctx);
    let body = render_template(raw_body, wf_name, trigger_source, ctx);
    let res_logs = coord
        .dispatcher
        .broadcast_notification(
            &cfg_app,
            &coord.gdrive.get_client(),
            "sync_task",
            &title,
            &body,
        )
        .await;
    let summary = if res_logs.is_empty() {
        format!("已发送通知（无启用推送渠道）：{}", title)
    } else {
        res_logs.join("；")
    };
    Ok(NodeExecOutput::with_summary(summary))
}

pub(crate) async fn exec_http_request(
    coord: &SyncCoordinator,
    wf_name: &str,
    trigger_source: &str,
    cfg: &Value,
    ctx: &UpstreamContext,
) -> Result<NodeExecOutput> {
    let url = cfg
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if url.is_empty() {
        bail!("未配置 HTTP 请求 URL");
    }
    coord.dispatcher.validate_outbound_url(url)?;

    let method = cfg
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or("POST")
        .to_uppercase();
    let raw_body = cfg.get("body").and_then(|v| v.as_str()).unwrap_or("");
    let rendered_body = render_template(raw_body, wf_name, trigger_source, ctx);
    let client = &coord.dispatcher.lan_client;
    let mut req = match method.as_str() {
        "GET" => client.get(url),
        "PUT" => client.put(url),
        "DELETE" => client.delete(url),
        _ => client.post(url),
    };
    if let Some(hdrs) = cfg.get("headers").and_then(|v| v.as_object()) {
        for (k, v) in hdrs {
            if let Some(vs) = v.as_str() {
                req = req.header(k.as_str(), vs);
            }
        }
    }
    if method != "GET" && !rendered_body.trim().is_empty() {
        req = req
            .header("Content-Type", "application/json")
            .body(rendered_body);
    }

    let resp = req.send().await?;
    let code = resp.status();
    let txt = resp.text().await.unwrap_or_default();
    if !code.is_success() {
        tracing::warn!(
            method = %method,
            url = %url,
            status = code.as_u16(),
            body_snippet = %truncate_body_for_log(&txt, 256),
            "Workflow http_request received non-success status"
        );
        bail!("HTTP {} {} 返回 HTTP {}", method, url, code.as_u16());
    }
    Ok(NodeExecOutput::with_summary(format!(
        "HTTP {} {} -> {}",
        method,
        url,
        code.as_u16()
    )))
}
