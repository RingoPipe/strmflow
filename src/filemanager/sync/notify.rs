use super::super::types::{FmNotifyRefreshReq, FmOpResult};
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::DownstreamChangeEvent;
use anyhow::Result;

fn normalize_refresh_paths(paths: &[String], drive_prefix: Option<&str>) -> Vec<String> {
    paths
        .iter()
        .map(|raw| {
            let p = raw.trim().replace('\\', "/");
            let Some(prefix) = drive_prefix else {
                return p;
            };
            if p == prefix || p.starts_with(&format!("{}/", prefix)) {
                return p;
            }
            let rel = p.trim_start_matches('/');
            if rel.is_empty() {
                prefix.to_string()
            } else {
                format!("{}/{}", prefix, rel)
            }
        })
        .collect()
}

pub async fn notify_refresh_paths(
    coord: &SyncCoordinator,
    req: &FmNotifyRefreshReq,
) -> Result<FmOpResult> {
    let cfg = coord.db.load_config()?;
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    if req.paths.is_empty() {
        return Ok(out);
    }

    let drive_prefix = if req.medium == "gdrive" && !req.drive_id.trim().is_empty() {
        coord
            .db
            .get_drive(req.drive_id.trim())
            .await?
            .map(|d| format!("/{}", d.drive_name.trim_matches('/')))
    } else {
        None
    };
    let normalized_paths = normalize_refresh_paths(&req.paths, drive_prefix.as_deref());

    if req.refresh_rclone {
        let hints: Vec<RcloneRefreshHint> = normalized_paths
            .iter()
            .map(|p| RcloneRefreshHint {
                path: p.clone(),
                is_dir: true,
                is_deleted: false,
            })
            .collect();
        let logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                &hints,
                true,
            )
            .await;
        for m in logs {
            coord.emit_log("INFO", "Rclone", m.clone());
            out.messages.push(m);
            out.succeeded += 1;
        }
    }

    if req.refresh_emby {
        if req.medium == "gdrive" {
            let note = "云端路径直接通知 Emby 依赖「媒体服务器」中的路径映射；若未映射，建议切换到对应本地 STRM 目录触发刷新。".to_string();
            coord.emit_log("WARN", "Emby", note.clone());
            out.messages.push(note);
        }
        let events: Vec<DownstreamChangeEvent> = normalized_paths
            .iter()
            .map(|p| DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "folder".into(),
                is_dir: true,
                cloud_rel_path: p.clone(),
                local_path: p.clone(),
                file_size: 0,
            })
            .collect();
        let logs = coord
            .dispatcher
            .notify_emby_changes(&cfg.emby_servers, &events, &[])
            .await;
        for m in logs {
            coord.emit_log("INFO", "Emby", m.clone());
            out.messages.push(m);
            out.succeeded += 1;
        }
    }

    Ok(out)
}
