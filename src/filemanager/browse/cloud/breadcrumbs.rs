use crate::db::Database;
use crate::filemanager::types::FmBreadcrumb;
use crate::models::{CloudNode, DriveRecord};
use anyhow::Result;

pub(super) fn walk_cloud_breadcrumbs<F>(
    drive_id: &str,
    folder_id: &str,
    mut get_node: F,
) -> Result<Vec<(String, String)>>
where
    F: FnMut(&str) -> Result<Option<CloudNode>>,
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

pub(super) fn build_cloud_breadcrumbs(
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
