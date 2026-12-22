use crate::job_control::JobControl;
use crate::models::{DriveRecord, GoogleAccount};
use crate::sa_provision::SaProvisionService;
use anyhow::Result;
use std::sync::Arc;
use tokio::sync::Semaphore;

async fn acquire_probe_permit_cancellable(
    sem: &Arc<Semaphore>,
    control: Option<&JobControl>,
) -> Result<Option<tokio::sync::OwnedSemaphorePermit>> {
    let Some(ctrl) = control else {
        return Ok(Some(sem.clone().acquire_owned().await?));
    };
    loop {
        if ctrl.wait_if_paused_or_cancelled().await {
            return Ok(None);
        }
        let permit = tokio::select! {
            biased;
            _ = ctrl.cancelled() => return Ok(None),
            res = sem.clone().acquire_owned() => res?,
        };
        if ctrl.is_cancelled() {
            drop(permit);
            return Ok(None);
        }
        if ctrl.is_paused() {
            drop(permit);
            continue;
        }
        return Ok(Some(permit));
    }
}

impl SaProvisionService {
    pub(crate) async fn refresh_sa_drive_role_cache(
        &self,
        target_drives: &[DriveRecord],
        target_accounts: &[GoogleAccount],
        control: Option<&JobControl>,
    ) -> Result<()> {
        let sem = Arc::new(Semaphore::new(12));
        let mut join_set = tokio::task::JoinSet::new();
        let mut cancelled = false;
        'outer: for drv in target_drives {
            for acc in target_accounts {
                let Some(permit) = acquire_probe_permit_cancellable(&sem, control).await? else {
                    cancelled = true;
                    break 'outer;
                };
                let hub = self.gdrive.clone();
                let acc_c = acc.clone();
                let did = drv.drive_id.clone();
                let is_td = drv.is_team_drive;
                join_set.spawn(async move {
                    let _p = permit;
                    hub.drive()
                        .probe_account_drive_role(&acc_c, &did, is_td)
                        .await
                });
            }
        }
        if cancelled {
            join_set.abort_all();
            return Ok(());
        }
        let mut roles = Vec::with_capacity(join_set.len());
        if let Some(ctrl) = control {
            loop {
                if ctrl.is_cancelled() {
                    join_set.abort_all();
                    return Ok(());
                }
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => {
                        join_set.abort_all();
                        return Ok(());
                    }
                    res = join_set.join_next() => {
                        let Some(res) = res else {
                            break;
                        };
                        if let Ok(role) = res {
                            roles.push(role);
                        }
                    }
                }
            }
        } else {
            while let Some(res) = join_set.join_next().await {
                if let Ok(role) = res {
                    roles.push(role);
                }
            }
        }
        if !roles.is_empty() {
            let _ = self.db.upsert_account_drive_roles_batch(&roles).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod drop_cancel_tests {
    use super::*;
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::GoogleAuthType;
    use axum::{routing::get, Json, Router};
    use chrono::Utc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn test_refresh_sa_drive_role_cache_drop_without_control_aborts_probes() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_c = Arc::clone(&hits);
        let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(0usize);
        let (release_tx, release_rx) = tokio::sync::watch::channel(false);

        let app = Router::new().route(
            "/drive/v3/drives/:drive_id",
            get(move || {
                let hits = Arc::clone(&hits_c);
                let entered = entered_tx.clone();
                let mut rel = release_rx.clone();
                async move {
                    let count = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = entered.send(count);
                    let _ = rel.wait_for(|&v| v).await;
                    Json(serde_json::json!({
                        "id": "drv_sa_drop",
                        "name": "SA Drop Drive",
                        "capabilities": { "canListChildren": true }
                    }))
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("sa_role_cache_drop.db")).unwrap();
        let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();

        let account_count = 20usize;
        let mut accounts = Vec::with_capacity(account_count);
        for i in 0..account_count {
            let acc_id = format!("sa-perm-drop-{}", i);
            let acc = GoogleAccount {
                id: acc_id.clone(),
                name: format!("SA Perm {}", i),
                email: format!("sa-perm-{}@demo.iam.gserviceaccount.com", i),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: String::new(),
                sa_project_id: "proj-perm".into(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: Some(500.0),
                enabled: true,
                read_only_lock: true,
                created_at: Utc::now(),
            };
            gdrive.seed_test_access_token(&acc_id, "tok-perm-drop");
            accounts.push(acc);
        }

        let drives = vec![DriveRecord {
            drive_id: "drv_sa_drop".into(),
            account_id: "sa-perm-drop-0".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "SA Drop Drive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        }];

        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap())
            .with_disk_logging_disabled();
        let svc = SaProvisionService::from_coordinator(&coord);

        {
            let fut = svc.refresh_sa_drive_role_cache(&drives, &accounts, None);
            tokio::pin!(fut);
            tokio::select! {
                _ = &mut fut => panic!("refresh_sa_drive_role_cache should wait on release gate"),
                res = entered_rx.wait_for(|&n| n >= 1) => {
                    res.unwrap();
                }
            }
        }

        release_tx.send(true).unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        let hits_after_drop = hits.load(Ordering::SeqCst);
        assert!(
            hits_after_drop < account_count,
            "dropping refresh_sa_drive_role_cache with control: None must abort remaining probes, got {}/{}",
            hits_after_drop,
            account_count
        );
        assert!(
            db.list_account_drive_roles().await.unwrap().is_empty(),
            "dropped role cache refresh must not persist partial roles"
        );

        srv.abort();
        coord.shutdown_log_writer().await;
    }
}
