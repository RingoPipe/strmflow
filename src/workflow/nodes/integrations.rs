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

    let report = if path.is_empty() {
        coord
            .dispatcher
            .full_refresh_rclone_targets_report(&cfg_app.rclone_targets)
            .await
    } else {
        let hints = vec![RcloneRefreshHint {
            path,
            is_dir: true,
            is_deleted: false,
        }];
        coord
            .dispatcher
            .notify_rclone_report(
                &cfg_app.rclone_shared_mappings,
                &cfg_app.rclone_targets,
                &hints,
                true,
            )
            .await
    };

    if report.has_failures() {
        bail!("{}", report.failed.join("；"));
    }
    let summary = if report.is_empty() {
        "未配置已启用的 Rclone 目标".to_string()
    } else {
        report.into_logs().join("；")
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
    let report = coord
        .dispatcher
        .broadcast_notification_report(
            &cfg_app,
            &coord.gdrive.get_client(),
            "sync_task",
            &title,
            &body,
        )
        .await;
    if report.has_failures() {
        bail!("{}", report.failed.join("；"));
    }
    let summary = if report.is_empty() {
        format!("已发送通知（无启用推送渠道）：{}", title)
    } else {
        report.into_logs().join("；")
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
    let url = cfg.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    if url.is_empty() {
        bail!("未配置 HTTP 请求 URL");
    }
    let method = cfg
        .get("method")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("POST")
        .to_uppercase();
    let raw_body = cfg.get("body").and_then(|v| v.as_str()).unwrap_or("");
    let rendered_body = render_template(raw_body, wf_name, trigger_source, ctx);
    let headers: Vec<(&str, &str)> = cfg
        .get("headers")
        .and_then(|v| v.as_object())
        .map(|hdrs| {
            hdrs.iter()
                .filter_map(|(k, v)| v.as_str().map(|vs| (k.as_str(), vs)))
                .collect()
        })
        .unwrap_or_default();

    let (code, txt) = coord
        .dispatcher
        .send_workflow_http_request(&method, url, &headers, Some(rendered_body))
        .await?;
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
