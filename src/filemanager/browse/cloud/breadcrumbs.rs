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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn make_drive(id: &str, name: &str) -> DriveRecord {
        DriveRecord {
            drive_id: id.into(),
            drive_name: name.into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
            provider_type: Default::default(),
            provider_config_json: "{}".into(),
        }
    }

    fn make_folder(id: &str, parent_id: &str, name: &str) -> CloudNode {
        CloudNode {
            id: id.into(),
            drive_id: "drv1".into(),
            parent_id: parent_id.into(),
            name: name.into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }
    }

    #[test]
    fn test_walk_and_build_cloud_breadcrumbs_root_nested_missing_and_cycle() {
        let drive = make_drive("drv1", "MediaDrive");
        let mut nodes = HashMap::new();
        nodes.insert(
            "f_movies".to_string(),
            make_folder("f_movies", "drv1", "Movies"),
        );
        nodes.insert(
            "f_scifi".to_string(),
            make_folder("f_scifi", "f_movies", "Sci/Fi"),
        );
        nodes.insert(
            "f_orphan".to_string(),
            make_folder("f_orphan", "missing_parent", "Orphan"),
        );
        nodes.insert(
            "f_cyc_a".to_string(),
            make_folder("f_cyc_a", "f_cyc_b", "CycleA"),
        );
        nodes.insert(
            "f_cyc_b".to_string(),
            make_folder("f_cyc_b", "f_cyc_a", "CycleB"),
        );

        let root_crumbs =
            walk_cloud_breadcrumbs("drv1", "drv1", |id| Ok(nodes.get(id).cloned())).unwrap();
        assert!(root_crumbs.is_empty());
        let (root_bc, root_path) = build_cloud_breadcrumbs(&drive, root_crumbs);
        assert_eq!(root_path, "/MediaDrive");
        assert_eq!(root_bc.len(), 1);
        assert_eq!(root_bc[0].id, "drv1");

        let nested =
            walk_cloud_breadcrumbs("drv1", "f_scifi", |id| Ok(nodes.get(id).cloned())).unwrap();
        let (nested_bc, nested_path) = build_cloud_breadcrumbs(&drive, nested);
        assert_eq!(nested_bc.len(), 3);
        assert_eq!(nested_bc[1].name, "Movies");
        assert_eq!(nested_bc[2].id, "f_scifi");
        assert!(!nested_bc[2].name.contains('/'));
        assert_eq!(nested_path, nested_bc[2].path);

        let orphan =
            walk_cloud_breadcrumbs("drv1", "f_orphan", |id| Ok(nodes.get(id).cloned())).unwrap();
        assert_eq!(orphan.len(), 1);
        assert_eq!(orphan[0].0, "f_orphan");

        let cyclic =
            walk_cloud_breadcrumbs("drv1", "f_cyc_a", |id| Ok(nodes.get(id).cloned())).unwrap();
        assert_eq!(cyclic.len(), 64);
    }
}
