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
        let report = coord
            .dispatcher
            .notify_rclone_report(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                &hints,
                true,
            )
            .await;
        for (is_failure, m) in report.into_classified_logs() {
            if is_failure {
                coord.emit_log("WARN", "Rclone", m.clone());
                out.errors.push(m);
                out.failed += 1;
            } else {
                coord.emit_log("INFO", "Rclone", m.clone());
                out.messages.push(m);
                out.succeeded += 1;
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::models::RcloneTarget;
    use axum::{http::StatusCode, routing::post, Router};

    #[tokio::test]
    async fn test_notify_refresh_paths_logs_rclone_failures_at_warn_and_counts_failed() {
        let app = Router::new()
            .route("/ok/vfs/refresh", post(|| async { StatusCode::OK }))
            .route(
                "/fail/vfs/refresh",
                post(|| async { StatusCode::FORBIDDEN }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp = std::env::temp_dir().join(format!(
            "strmflow_fm_notify_warn_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let db = Database::open(&tmp.join("test.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.rclone_targets = vec![
            RcloneTarget {
                id: "rc-ok".into(),
                name: "RcloneOK".into(),
                enabled: true,
                host: format!("http://{}/ok", addr),
                endpoint: "/vfs/refresh".into(),
                username: String::new(),
                password: String::new(),
                clear_password: false,
                timeout_seconds: 5,
                wait_sync: true,
                regex_mappings: vec![],
                mappings: vec![],
            },
            RcloneTarget {
                id: "rc-fail".into(),
                name: "RcloneFail".into(),
                enabled: true,
                host: format!("http://{}/fail", addr),
                endpoint: "/vfs/refresh".into(),
                username: String::new(),
                password: String::new(),
                clear_password: false,
                timeout_seconds: 5,
                wait_sync: true,
                regex_mappings: vec![],
                mappings: vec![],
            },
        ];
        db.save_config(&cfg).await.unwrap();

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let res = notify_refresh_paths(
            &coord,
            &FmNotifyRefreshReq {
                medium: "local".into(),
                drive_id: String::new(),
                paths: vec!["/Movies/Demo".into()],
                refresh_rclone: true,
                refresh_emby: false,
            },
        )
        .await
        .unwrap();

        assert_eq!(res.succeeded, 2);
        assert_eq!(res.failed, 2);
        assert_eq!(res.messages.len(), 2);
        assert_eq!(res.errors.len(), 2);
        assert!(res.errors.iter().all(|e| e.contains("RcloneFail")));

        let logs = coord.get_buffered_logs();
        assert!(
            logs.iter().any(|ev| ev.scope == "Rclone"
                && ev.level == "WARN"
                && ev.message.contains("RcloneFail")),
            "expected WARN log for failed Rclone target, got: {:?}",
            logs
        );
        assert!(
            logs.iter().any(|ev| ev.scope == "Rclone"
                && ev.level == "INFO"
                && ev.message.contains("RcloneOK")),
            "expected INFO log for succeeded Rclone target, got: {:?}",
            logs
        );

        server.abort();
        coord.shutdown_log_writer().await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_normalize_refresh_paths_with_and_without_drive_prefix() {
        let raw = vec![
            r"  \Movies\SciFi  ".to_string(),
            "/DriveA/Series/S01".to_string(),
            "/DriveA".to_string(),
            "   ///  ".to_string(),
        ];

        let no_prefix = normalize_refresh_paths(&raw, None);
        assert_eq!(
            no_prefix,
            vec!["/Movies/SciFi", "/DriveA/Series/S01", "/DriveA", "///",]
        );

        let with_prefix = normalize_refresh_paths(&raw, Some("/DriveA"));
        assert_eq!(
            with_prefix,
            vec![
                "/DriveA/Movies/SciFi",
                "/DriveA/Series/S01",
                "/DriveA",
                "/DriveA",
            ]
        );
    }

    #[tokio::test]
    async fn test_notify_refresh_paths_empty_and_gdrive_emby_note() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(&tmp.path().join("notify_edge.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let empty = notify_refresh_paths(
            &coord,
            &FmNotifyRefreshReq {
                medium: "local".into(),
                drive_id: String::new(),
                paths: vec![],
                refresh_rclone: true,
                refresh_emby: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(empty.succeeded, 0);
        assert_eq!(empty.failed, 0);
        assert!(empty.messages.is_empty());
        assert!(empty.errors.is_empty());

        let gdrive_emby = notify_refresh_paths(
            &coord,
            &FmNotifyRefreshReq {
                medium: "gdrive".into(),
                drive_id: String::new(),
                paths: vec!["/Movies".into()],
                refresh_rclone: false,
                refresh_emby: true,
            },
        )
        .await
        .unwrap();
        assert!(gdrive_emby.messages.iter().any(|m| m.contains("路径映射")));
        assert!(coord
            .get_buffered_logs()
            .iter()
            .any(|ev| ev.scope == "Emby" && ev.level == "WARN"));

        coord.shutdown_log_writer().await;
    }
}
