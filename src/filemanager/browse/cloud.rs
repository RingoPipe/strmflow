use super::super::rename::classify_media_kind;
use super::super::resolve_cloud_folder_in_drive;
use super::super::types::{
    FmBreadcrumb, FmEntry, FmListQuery, FmListResp, FmSearchQuery, FmSearchResp, FmStorageMedium,
};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::{mask_email, DriveRecord, GoogleAccount};
use anyhow::{anyhow, Result};

pub(super) struct FmDriveCarrierMeta {
    pub(super) account_name: String,
    pub(super) account_email: String,
    pub(super) pool_name: String,
    pub(super) pool_size: usize,
    pub(super) pool_projects: usize,
    pub(super) read_only: bool,
    pub(super) read_stream_summary: String,
    pub(super) write_stream_summary: String,
}

pub(super) async fn describe_drive_carrier(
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

pub(super) async fn append_cloud_storage_media(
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

fn walk_cloud_breadcrumbs<F>(
    drive_id: &str,
    folder_id: &str,
    mut get_node: F,
) -> Result<Vec<(String, String)>>
where
    F: FnMut(&str) -> Result<Option<crate::models::CloudNode>>,
{
    let mut crumbs = Vec::new();
    let mut walk_id = folder_id.to_string();
    let mut guard = 0usize;
    while !walk_id.is_empty() && walk_id != drive_id && guard < 64 {
        guard += 1;
        let Some(node) = get_node(&walk_id)? else {
            break;
        };
        crumbs.push((
            node.id.clone(),
            Database::sanitize_drive_segment(&node.name),
        ));
        walk_id = node.parent_id;
    }
    crumbs.reverse();
    Ok(crumbs)
}

fn build_cloud_breadcrumbs(
    drive: &DriveRecord,
    crumbs: Vec<(String, String)>,
) -> (Vec<FmBreadcrumb>, String) {
    let mut breadcrumbs = vec![FmBreadcrumb {
        id: drive.drive_id.clone(),
        name: drive.drive_name.clone(),
        path: format!("/{}", drive.drive_name),
    }];
    let mut acc_path = format!("/{}", drive.drive_name);
    for (nid, seg) in crumbs {
        acc_path = format!("{}/{}", acc_path, seg);
        breadcrumbs.push(FmBreadcrumb {
            id: nid,
            name: seg,
            path: acc_path.clone(),
        });
    }
    (breadcrumbs, acc_path)
}

async fn load_cloud_folder_nodes(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    acc: &GoogleAccount,
    fid: &str,
    live: bool,
) -> Result<(
    Vec<crate::models::CloudNode>,
    &'static str,
    Vec<(String, String)>,
)> {
    let drive_id_w = drive.drive_id.clone();
    let fid_w = fid.to_string();
    if live || drive.total_nodes == 0 {
        let live_nodes = coord
            .list_live_folder_children_for_drive(drive, acc, fid)
            .await?;
        let crumbs = if !drive.start_page_token.trim().is_empty() {
            coord
                .db
                .run_blocking(move |db| {
                    walk_cloud_breadcrumbs(&drive_id_w, &fid_w, |id| db.get_node(id))
                })
                .await?
        } else {
            let live_for_db = live_nodes.clone();
            let drive_lock = coord.lock_for_drive(&drive.drive_id);
            let _guard = drive_lock.lock().await;
            coord
                .db
                .run_blocking_write(move |db| {
                    let still_untokenized = db
                        .get_drive(&drive_id_w)?
                        .map(|d| d.start_page_token.trim().is_empty())
                        .unwrap_or(false);
                    if still_untokenized {
                        db.replace_folder_direct_children(&drive_id_w, &fid_w, &live_for_db)?;
                    }
                    walk_cloud_breadcrumbs(&drive_id_w, &fid_w, |id| db.get_node(id))
                })
                .await?
        };
        return Ok((live_nodes, "live_api", crumbs));
    }

    let (cached, crumbs) = coord
        .db
        .run_blocking(move |db| {
            let cached = db.browse_children(&drive_id_w, &fid_w)?;
            let crumbs = walk_cloud_breadcrumbs(&drive_id_w, &fid_w, |id| db.get_node(id))?;
            Ok((cached, crumbs))
        })
        .await?;
    Ok((cached, "tree", crumbs))
}

pub(super) async fn list_cloud_directory(
    coord: &SyncCoordinator,
    q: &FmListQuery,
) -> Result<FmListResp> {
    let drive_id_q = q.drive_id.trim().to_string();
    let folder_id_q = q.folder_id.clone();
    let (drive, acc, fid) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_q))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let fid = resolve_cloud_folder_in_drive(&db, &folder_id_q, &drive.drive_id)?;
            Ok((drive, acc, fid))
        })
        .await?;

    let (nodes, source, crumbs) =
        load_cloud_folder_nodes(coord, &drive, &acc, &fid, q.live).await?;
    let (breadcrumbs, current_path) = build_cloud_breadcrumbs(&drive, crumbs);

    let mut entries = Vec::with_capacity(nodes.len());
    for n in nodes {
        let safe_name = Database::sanitize_drive_segment(&n.name);
        let (ext, media_kind) = classify_media_kind(&n.name, n.is_dir);
        let full_p = format!("{}/{}", current_path.trim_end_matches('/'), safe_name);
        entries.push(FmEntry {
            id: n.id,
            name: n.name,
            path: full_p,
            parent_id: fid.clone(),
            is_dir: n.is_dir,
            size: n.size,
            modified_time: n.modified_time,
            ext,
            media_kind,
            strm_target: None,
        });
    }

    let carrier = describe_drive_carrier(coord, &drive, Some(&acc)).await;
    Ok(FmListResp {
        medium: "gdrive".into(),
        drive_id: drive.drive_id,
        current_id: fid,
        current_path,
        source: source.into(),
        read_only: carrier.read_only,
        account_name: carrier.account_name,
        account_email: carrier.account_email,
        pool_name: carrier.pool_name,
        pool_size: carrier.pool_size,
        pool_projects: carrier.pool_projects,
        read_stream_summary: carrier.read_stream_summary,
        write_stream_summary: carrier.write_stream_summary,
        breadcrumbs,
        entries,
    })
}

pub(super) async fn search_cloud_files(
    coord: &SyncCoordinator,
    q: &FmSearchQuery,
    kw: &str,
    limit: usize,
) -> Result<FmSearchResp> {
    let rows = coord
        .db
        .search_drive_nodes(q.drive_id.trim(), kw, q.kind.as_str(), limit + 1)
        .await?;
    let truncated = rows.len() > limit;
    let entries = rows
        .into_iter()
        .take(limit)
        .map(|(n, full_path)| {
            let (ext, media_kind) = classify_media_kind(&n.name, n.is_dir);
            FmEntry {
                id: n.id,
                name: n.name,
                path: full_path,
                parent_id: n.parent_id,
                is_dir: n.is_dir,
                size: n.size,
                modified_time: n.modified_time,
                ext,
                media_kind,
                strm_target: None,
            }
        })
        .collect();
    Ok(FmSearchResp {
        medium: "gdrive".into(),
        query: kw.to_string(),
        truncated,
        entries,
    })
}
