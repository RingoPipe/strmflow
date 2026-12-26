use super::DedupePoolConfig;
use crate::engine::lifecycle::ActiveJobGuard;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{CloudNode, DriveDedupeOptions, DriveRecord, GoogleAccount};
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;

pub(super) fn explicit_write_pool(opts: &DriveDedupeOptions) -> Option<&str> {
    let trimmed = opts.write_pool_id.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

pub(super) fn validate_write_accounts(
    acc: &GoogleAccount,
    explicit_wp: Option<&str>,
    write_accts: &[GoogleAccount],
) -> Result<()> {
    if !write_accts.is_empty() {
        return Ok(());
    }
    if explicit_wp.is_some() {
        bail!(
            "所选写入号池内没有可用的内容管理员/管理员账号（可能均已开启只读保护锁或仅为查看者），无法执行真实云端整合"
        );
    }
    bail!(
        "账号 '{}' 已开启只读保护锁或缺少写权限，且当前网盘号池内无可用内容管理员账号，无法执行真实云端整合（可先使用 Dry-Run 预览，或配置内容管理员可写号池 / 关闭主账号只读锁）",
        acc.name
    );
}

pub(super) async fn load_drive_and_account(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<(DriveRecord, GoogleAccount)> {
    let drive_id_owned = drive_id.to_string();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_owned)?
                .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_owned))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("Google 账号 '{}' 不存在", drive.account_id))?;
            Ok((drive, acc))
        })
        .await
}

pub(super) async fn resolve_dedupe_pools_and_validate(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    acc: &GoogleAccount,
    opts: &DriveDedupeOptions,
) -> Result<DedupePoolConfig> {
    let (read_accts, read_pkey, read_strat, _rc, read_cd) =
        coord.resolve_drive_read_pool(drive, acc).await;
    let explicit_wp = explicit_write_pool(opts);
    let (write_accts, write_pkey, write_strat, write_cd) = coord
        .resolve_drive_write_pool(drive, acc, explicit_wp, true)
        .await;
    if !opts.dry_run {
        validate_write_accounts(acc, explicit_wp, &write_accts)?;
    }
    let eff_conc = SyncCoordinator::resolve_cloud_write_streams(
        opts.concurrency,
        write_accts.len(),
        opts.allow_over_cap,
    )
    .max(1);
    Ok(DedupePoolConfig {
        read_accts: Arc::new(read_accts),
        read_pkey,
        read_strat,
        read_cd,
        write_accts: Arc::new(write_accts),
        write_pkey,
        write_strat,
        write_cd,
        eff_conc,
    })
}

pub(super) fn init_dedupe_job_control(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    opts: &DriveDedupeOptions,
    pool: &DedupePoolConfig,
    existing_job: Option<(String, Arc<JobControl>)>,
    parent_ctrl: Option<&JobControl>,
) -> (
    Option<ActiveJobGuard>,
    Option<String>,
    Option<Arc<JobControl>>,
) {
    if let Some((jid, ctrl)) = existing_job {
        return (None, Some(jid), Some(ctrl));
    }
    if !opts.dry_run {
        let init_phase = format!(
            "正在合并同名目录与清理重复文件（{} 写入流 · 载体 {} 可写号）...",
            pool.eff_conc,
            pool.write_accts.len()
        );
        let g = coord.begin_job(
            "drive_dedupe",
            &drive.drive_id,
            &drive.drive_name,
            "批量整合去重",
            &init_phase,
        );
        let jid = g.id().to_string();
        let ctrl = g.control();
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }
        return (Some(g), Some(jid), Some(ctrl));
    }
    if let Some(p) = parent_ctrl {
        let ctrl = Arc::new(JobControl::new());
        p.link_child(&ctrl);
        return (None, None, Some(ctrl));
    }
    (None, None, None)
}

pub(super) async fn load_scoped_dedupe_nodes(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    opts: &DriveDedupeOptions,
) -> Result<Vec<CloudNode>> {
    let drive_root_path = format!("/{}", drive.drive_name.trim_matches('/'));
    let scope_prefix = if opts.path_prefix.trim().is_empty() || opts.path_prefix.trim() == "/" {
        drive_root_path.clone()
    } else {
        SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &opts.path_prefix)
    };
    let rel_segments: Vec<String> = SyncCoordinator::strip_monitor_scope(
        &scope_prefix,
        &drive_root_path,
    )
    .map_or_else(Vec::new, |rel| {
        rel.split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    });

    if rel_segments.is_empty() {
        coord.db.list_all_drive_nodes(&drive.drive_id).await
    } else {
        coord
            .db
            .list_drive_nodes_for_scope(&drive.drive_id, &rel_segments)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_account(name: &str) -> GoogleAccount {
        GoogleAccount {
            id: format!("acc_{name}"),
            name: name.to_string(),
            email: format!("{name}@example.com"),
            auth_type: Default::default(),
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            oauth_scopes: String::new(),
            created_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn explicit_write_pool_trims_and_ignores_blank() {
        let mut opts = DriveDedupeOptions::default();
        assert_eq!(explicit_write_pool(&opts), None);

        opts.write_pool_id = "   \t  ".to_string();
        assert_eq!(explicit_write_pool(&opts), None);

        opts.write_pool_id = "  pool_writer_1  ".to_string();
        assert_eq!(explicit_write_pool(&opts), Some("pool_writer_1"));
    }

    #[test]
    fn validate_write_accounts_distinguishes_pool_and_account_errors() {
        let primary = test_account("PrimaryDriveAccount");
        assert!(validate_write_accounts(&primary, None, std::slice::from_ref(&primary)).is_ok());

        let pool_err = validate_write_accounts(&primary, Some("pool_1"), &[])
            .expect_err("empty explicit write pool must fail");
        assert!(pool_err.to_string().contains("所选写入号池内没有可用"));

        let acct_err = validate_write_accounts(&primary, None, &[])
            .expect_err("empty default write accounts must fail");
        assert!(acct_err.to_string().contains("PrimaryDriveAccount"));
    }
}
