use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{run_blocking_fs, BlockingFsTier};
use crate::filemanager::types::FmStorageMedium;
use crate::models::{AppConfig, SyncTask};
use anyhow::Result;
use std::collections::HashSet;
use std::path::Path;

fn push_local_medium(
    media: &mut Vec<FmStorageMedium>,
    seen_local: &mut HashSet<String>,
    id: String,
    group: &str,
    label: String,
    path_s: String,
    removable: bool,
) {
    let norm = path_s.trim().trim_end_matches(['/', '\\']).to_string();
    let norm = if norm.is_empty() && path_s.trim().starts_with('/') {
        "/".to_string()
    } else {
        norm
    };
    if norm.is_empty() || !seen_local.insert(norm.clone()) {
        return;
    }
    let exists = Path::new(&norm).exists();
    media.push(FmStorageMedium {
        id,
        medium: "local".into(),
        group: group.into(),
        label,
        subtitle: if exists {
            norm.clone()
        } else {
            format!("{} (目录暂不存在)", norm)
        },
        root_path: norm,
        drive_id: String::new(),
        read_only: false,
        removable,
        exists,
        account_name: String::new(),
        account_email: String::new(),
        pool_name: String::new(),
        pool_size: 0,
        pool_projects: 0,
        read_stream_summary: String::new(),
        write_stream_summary: String::new(),
    });
}

pub(in crate::filemanager::browse) async fn collect_local_storage_media(
    coord: &SyncCoordinator,
    cfg: AppConfig,
    tasks: Vec<SyncTask>,
) -> Result<Vec<FmStorageMedium>> {
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "探测本地存储介质",
        move || {
            let mut media: Vec<FmStorageMedium> = Vec::new();
            let mut seen_local: HashSet<String> = HashSet::new();

            for r in &cfg.file_manager_roots {
                push_local_medium(
                    &mut media,
                    &mut seen_local,
                    r.id.clone(),
                    "local",
                    r.name.clone(),
                    r.path.clone(),
                    true,
                );
            }

            if Path::new("/Media").exists() {
                push_local_medium(
                    &mut media,
                    &mut seen_local,
                    "auto-media".into(),
                    "local",
                    "媒体根目录 (/Media)".into(),
                    "/Media".into(),
                    false,
                );
            }

            for t in &tasks {
                if !t.strm_output_dir.trim().is_empty() {
                    push_local_medium(
                        &mut media,
                        &mut seen_local,
                        format!("task-strm-{}", t.id),
                        "local",
                        format!("STRM · {}", t.name),
                        t.strm_output_dir.clone(),
                        false,
                    );
                }
                if !t.local_mount_root.trim().is_empty() {
                    push_local_medium(
                        &mut media,
                        &mut seen_local,
                        format!("task-mnt-{}", t.id),
                        "mount",
                        format!("挂载 · {}", t.name),
                        t.local_mount_root.clone(),
                        false,
                    );
                }
            }

            if !cfg.strm_defaults.default_strm_output_root.trim().is_empty() {
                push_local_medium(
                    &mut media,
                    &mut seen_local,
                    "default-strm".into(),
                    "local",
                    "默认 STRM 输出目录".into(),
                    cfg.strm_defaults.default_strm_output_root.clone(),
                    false,
                );
            }

            Ok(media)
        },
    )
    .await
}
