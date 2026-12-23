use crate::engine::SyncCoordinator;
use crate::filemanager::types::FmStorageMedium;
use crate::models::{mask_email, DriveRecord, GoogleAccount};

pub(in crate::filemanager::browse) struct FmDriveCarrierMeta {
    pub(in crate::filemanager::browse) account_name: String,
    pub(in crate::filemanager::browse) account_email: String,
    pub(in crate::filemanager::browse) pool_name: String,
    pub(in crate::filemanager::browse) pool_size: usize,
    pub(in crate::filemanager::browse) pool_projects: usize,
    pub(in crate::filemanager::browse) read_only: bool,
    pub(in crate::filemanager::browse) read_stream_summary: String,
    pub(in crate::filemanager::browse) write_stream_summary: String,
}

pub(in crate::filemanager::browse) async fn describe_drive_carrier(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    primary_acc: Option<&GoogleAccount>,
) -> FmDriveCarrierMeta {
    let account_name = primary_acc
        .map(|a| a.name.clone())
        .unwrap_or_else(|| "未绑定账号".into());
    let account_email = primary_acc
        .map(|a| mask_email(&a.email))
        .unwrap_or_default();

    let Some(acc) = primary_acc else {
        return FmDriveCarrierMeta {
            account_name,
            account_email,
            pool_name: String::new(),
            pool_size: 0,
            pool_projects: 0,
            read_only: true,
            read_stream_summary: "未绑定账号".into(),
            write_stream_summary: "只读（无主账号）".into(),
        };
    };

    let (read_accts, _, _, _, _) = coord.resolve_drive_read_pool(drive, acc).await;
    let pool_size = read_accts.len().max(1);
    let pool_projects = crate::gdrive::count_distinct_projects(&read_accts);
    let pool_name = if !drive.pool_id.trim().is_empty() {
        coord
            .db
            .get_pool(drive.pool_id.trim())
            .await
            .ok()
            .flatten()
            .map(|p| p.name)
            .unwrap_or_default()
    } else {
        String::new()
    };

    let dl_rec_cap = crate::gdrive::recommended_meta_download_stream_cap(pool_size, pool_projects);
    let dl_auto = crate::gdrive::auto_meta_download_streams(pool_size, pool_projects, 0);
    let read_stream_summary = if !pool_name.is_empty() && pool_size > 1 {
        format!(
            "号池「{}」({}号·{}项目) · 下载自动 {} 流 (上限 {} 流)",
            pool_name, pool_size, pool_projects, dl_auto, dl_rec_cap
        )
    } else {
        format!(
            "单账号「{}」· 下载自动 {} 流 (上限 {} 流)",
            account_name, dl_auto, dl_rec_cap
        )
    };

    let (write_accts, _, _, _) = coord.resolve_drive_write_pool(drive, acc, None, true).await;
    let write_n = write_accts.len();
    let effective_ro = acc.read_only_lock && write_n == 0;
    let write_stream_summary = if effective_ro {
        "只读锁定（仅可浏览与下载）".into()
    } else {
        let w_cap = crate::gdrive::recommended_cloud_write_stream_cap(write_n.max(1));
        let w_auto = crate::gdrive::auto_cloud_write_streams(write_n.max(1), 0);
        if write_n > 1 {
            format!(
                "可写载体 {} 号 · 写流自动 {} 流 (上限 {} 流)",
                write_n, w_auto, w_cap
            )
        } else {
            format!("单可写号 · 写流自动 {} 流 (上限 {} 流)", w_auto, w_cap)
        }
    };

    FmDriveCarrierMeta {
        account_name,
        account_email,
        pool_name,
        pool_size,
        pool_projects,
        read_only: effective_ro,
        read_stream_summary,
        write_stream_summary,
    }
}

pub(in crate::filemanager::browse) async fn append_cloud_storage_media(
    coord: &SyncCoordinator,
    drives: Vec<DriveRecord>,
    accounts: &[GoogleAccount],
    media: &mut Vec<FmStorageMedium>,
) {
    for d in drives {
        let acc = accounts.iter().find(|a| a.id == d.account_id);
        let meta = describe_drive_carrier(coord, &d, acc).await;
        let carrier_tag = if !meta.pool_name.is_empty() && meta.pool_size > 1 {
            format!("{} ({}号)", meta.pool_name, meta.pool_size)
        } else {
            meta.account_name.clone()
        };
        media.push(FmStorageMedium {
            id: format!("gd-{}", d.drive_id),
            medium: "gdrive".into(),
            group: "gdrive".into(),
            label: d.drive_name.clone(),
            subtitle: format!(
                "{} 节点 · {}{}",
                d.total_nodes,
                carrier_tag,
                if meta.read_only { " · 只读" } else { "" }
            ),
            root_path: format!("/{}", d.drive_name),
            drive_id: d.drive_id,
            read_only: meta.read_only,
            removable: false,
            exists: true,
            account_name: meta.account_name,
            account_email: meta.account_email,
            pool_name: meta.pool_name,
            pool_size: meta.pool_size,
            pool_projects: meta.pool_projects,
            read_stream_summary: meta.read_stream_summary,
            write_stream_summary: meta.write_stream_summary,
        });
    }
}
