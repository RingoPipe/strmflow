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

pub(crate) fn sanitize_url_for_log(raw: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(raw.trim()) else {
        return "<invalid-url>".to_string();
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        let _ = parsed.set_username("***");
        let _ = parsed.set_password(None);
    }
    if parsed.query().is_some() {
        let keys: Vec<String> = parsed.query_pairs().map(|(k, _)| k.into_owned()).collect();
        parsed.set_query(None);
        if !keys.is_empty() {
            let mut pairs = parsed.query_pairs_mut();
            for key in keys {
                pairs.append_pair(&key, "***");
            }
        }
    }
    parsed.set_fragment(None);
    parsed.to_string()
}

fn validate_http_method(raw: &str) -> Result<String> {
    let method = raw.trim().to_ascii_uppercase();
    match method.as_str() {
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS" => Ok(method),
        _ => bail!("不支持的 HTTP 请求方法 '{}'", raw.trim()),
    }
}

fn parse_http_headers(cfg: &Value) -> Result<Vec<(&str, &str)>> {
    let Some(raw_headers) = cfg.get("headers") else {
        return Ok(Vec::new());
    };
    if raw_headers.is_null() {
        return Ok(Vec::new());
    }
    let Some(hdrs) = raw_headers.as_object() else {
        bail!("HTTP 请求 headers 配置必须是 JSON 对象");
    };
    let mut out = Vec::with_capacity(hdrs.len());
    for (k, v) in hdrs {
        let key = k.trim();
        if key.is_empty() || key.chars().any(|c| c.is_control()) {
            bail!("HTTP 请求头名称包含非法控制字符或为空");
        }
        let Some(val) = v.as_str() else {
            bail!("HTTP 请求头 '{}' 的值必须是字符串", key);
        };
        if val.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
            bail!("HTTP 请求头 '{}' 的值包含非法换行或空字符", key);
        }
        out.push((key, val));
    }
    Ok(out)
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
    let method_raw = cfg
        .get("method")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("POST");
    let method = validate_http_method(method_raw)?;
    let raw_body = cfg.get("body").and_then(|v| v.as_str()).unwrap_or("");
    let rendered_body = render_template(raw_body, wf_name, trigger_source, ctx);
    let headers = parse_http_headers(cfg)?;
    let safe_url = sanitize_url_for_log(url);

    let (code, txt) = coord
        .dispatcher
        .send_workflow_http_request(&method, url, &headers, Some(rendered_body))
        .await?;
    if !code.is_success() {
        tracing::warn!(
            method = %method,
            url = %safe_url,
            status = code.as_u16(),
            body_snippet = %truncate_body_for_log(&txt, 256),
            "Workflow http_request received non-success status"
        );
        bail!("HTTP {} {} 返回 HTTP {}", method, safe_url, code.as_u16());
    }
    Ok(NodeExecOutput::with_summary(format!(
        "HTTP {} {} -> {}",
        method,
        safe_url,
        code.as_u16()
    )))
}
