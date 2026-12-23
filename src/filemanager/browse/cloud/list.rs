use super::breadcrumbs::{build_cloud_breadcrumbs, walk_cloud_breadcrumbs};
use super::media::describe_drive_carrier;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::filemanager::rename::classify_media_kind;
use crate::filemanager::resolve_cloud_folder_in_drive;
use crate::filemanager::types::{FmEntry, FmListQuery, FmListResp};
use crate::models::{CloudNode, DriveRecord, GoogleAccount};
use anyhow::{anyhow, Result};

async fn load_cloud_folder_nodes(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    acc: &GoogleAccount,
    fid: &str,
    live: bool,
) -> Result<(Vec<CloudNode>, &'static str, Vec<(String, String)>)> {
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

pub(in crate::filemanager::browse) async fn list_cloud_directory(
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
