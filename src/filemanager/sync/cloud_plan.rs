use super::super::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use super::super::security::path_to_display_slash;
use super::super::types::FmSyncSelectedResp;
use crate::engine::SyncCoordinator;
#[cfg(test)]
use crate::metadata::compute_file_md5;
use crate::metadata::{
    evaluate_cloud_alive_metadata, is_stream_tech_cache, AliveMetaDecision, CloudAliveMetaInput,
};
use crate::metadata_transfer::{MetaDownloadItem, MetaUploadItem};
use crate::models::{CloudNode, DownstreamChangeEvent, MetaDownloadSource, SyncTask};
use crate::strm::{
    build_strm_content, file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords,
    parse_ext_set, parse_keywords, write_strm_if_changed, ScopedRootValidator, StrmWriteOutcome,
};
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) struct SyncPlanInput {
    pub(super) coord: SyncCoordinator,
    pub(super) allowed_roots: Arc<Vec<PathBuf>>,
    pub(super) out_root: PathBuf,
    pub(super) base_task: SyncTask,
    pub(super) drive_name: String,
    pub(super) monitor_prefix: String,
    pub(super) has_writable_account: bool,
    pub(super) dry_run: bool,
    pub(super) candidates: Vec<(CloudNode, String)>,
}

pub(super) struct SyncPlanOutput {
    pub(super) out: FmSyncSelectedResp,
    pub(super) events: Vec<DownstreamChangeEvent>,
    pub(super) pending_dls: Vec<MetaDownloadItem>,
    pub(super) pending_ups: Vec<MetaUploadItem>,
}

struct SyncFilterSets {
    strm_exts: HashSet<String>,
    meta_exts: HashSet<String>,
    upload_exts: HashSet<String>,
    exclude_kw: Vec<String>,
    min_bytes: i64,
}

#[allow(clippy::too_many_arguments)]
fn process_strm_candidate(
    input: &SyncPlanInput,
    validator: &mut ScopedRootValidator,
    min_bytes: i64,
    node: CloudNode,
    full_cp: String,
    rel: &str,
    out: &mut FmSyncSelectedResp,
    events: &mut Vec<DownstreamChangeEvent>,
) {
    if node.size > 0 && node.size < min_bytes {
        out.skipped += 1;
        return;
    }
    let sp = match validator.target_strm_path(rel) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(
                rel = %rel,
                error = %e,
                "Skipping unsafe STRM path during fm sync_selected"
            );
            out.failed += 1;
            out.errors.push(format!("{}: {}", rel, e));
            return;
        }
    };
    let sp_display = path_to_display_slash(&sp);
    let link = build_strm_content(&input.base_task, &full_cp, rel);
    match write_strm_if_changed(
        &sp,
        &link,
        input.base_task.force_overwrite_strm,
        input.dry_run,
    ) {
        Ok(StrmWriteOutcome::Created) => {
            out.strm_created += 1;
            out.succeeded += 1;
            if out.messages.len() < 150 {
                out.messages
                    .push(format!("[+STRM] {}\n↳ 写入内容：{}", sp_display, link));
            }
            events.push(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: full_cp,
                local_path: sp.to_string_lossy().to_string(),
                file_size: node.size,
            });
        }
        Ok(StrmWriteOutcome::Updated) => {
            out.strm_updated += 1;
            out.succeeded += 1;
            if out.messages.len() < 150 {
                out.messages
                    .push(format!("[~STRM] {}\n↳ 写入内容：{}", sp_display, link));
            }
            events.push(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: full_cp,
                local_path: sp.to_string_lossy().to_string(),
                file_size: node.size,
            });
        }
        Ok(StrmWriteOutcome::Unchanged) => {
            out.skipped += 1;
            if input.dry_run && out.messages.len() < 30 {
                out.messages
                    .push(format!("[=已一致] {}\n↳ 写入内容：{}", sp_display, link));
            }
        }
        Err(e) => {
            out.failed += 1;
            out.errors.push(format!("{}: {}", sp_display, e));
        }
    }
}

#[cfg(test)]
pub(super) fn check_local_meta_same_content(dst: &Path, node: &CloudNode) -> bool {
    if !dst.exists() {
        return false;
    }
    if !node.md5_checksum.is_empty() {
        return compute_file_md5(dst)
            .map(|m| m.eq_ignore_ascii_case(&node.md5_checksum))
            .unwrap_or(false);
    }
    dst.metadata().map(|m| m.len() as i64).unwrap_or(-1) == node.size
}

#[allow(clippy::too_many_arguments)]
fn process_meta_candidate(
    input: &SyncPlanInput,
    validator: &mut ScopedRootValidator,
    upload_exts: &HashSet<String>,
    ext: &str,
    node: CloudNode,
    full_cp: String,
    rel: String,
    plan_out: &mut SyncPlanOutput,
) {
    let out = &mut plan_out.out;
    let pending_dls = &mut plan_out.pending_dls;
    let pending_ups = &mut plan_out.pending_ups;
    let dst = match validator.safe_join(&rel) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(
                rel = %rel,
                error = %e,
                "Skipping unsafe metadata path during fm sync_selected"
            );
            out.failed += 1;
            out.errors.push(format!("{}: {}", rel, e));
            return;
        }
    };
    let can_upload = input.has_writable_account
        && upload_exts.contains(ext)
        && !is_stream_tech_cache(&node.name);

    let dec = evaluate_cloud_alive_metadata(
        &input.base_task,
        CloudAliveMetaInput {
            local_path: &dst,
            cloud_size: node.size,
            cloud_md5: &node.md5_checksum,
            cloud_mtime: node.modified_time,
            allowed_for_upload: can_upload,
        },
    );

    match dec {
        AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud => {
            let is_overwrite = dec == AliveMetaDecision::OverwriteLocalFromCloud;
            let dst_display = path_to_display_slash(&dst);
            if input.dry_run {
                out.meta_downloaded += 1;
                out.succeeded += 1;
                if out.messages.len() < 150 {
                    out.messages.push(format!(
                        "[{}元数据] {}",
                        if is_overwrite { "~" } else { "+" },
                        dst_display
                    ));
                }
                return;
            }
            let use_local_mount = input.base_task.meta_download_source
                == MetaDownloadSource::LocalMount
                && !input.base_task.local_mount_root.trim().is_empty();
            pending_dls.push(MetaDownloadItem {
                node,
                full_cp,
                rel_path: rel,
                dst,
                dst_display,
                is_overwrite,
                use_local_mount,
                local_mount_root: input.base_task.local_mount_root.clone(),
            });
        }
        AliveMetaDecision::UploadOverwriteToCloud => {
            if input.dry_run {
                out.meta_uploaded += 1;
                out.succeeded += 1;
                if out.messages.len() < 150 {
                    out.messages.push(format!("[↑回传元数据] {}", rel));
                }
                return;
            }
            pending_ups.push(MetaUploadItem {
                drive_id: node.drive_id,
                parent_id: node.parent_id,
                existing_file_id: Some(node.id),
                file_name: node.name,
                rel_path: rel,
                src: dst,
                preloaded_bytes: None,
            });
        }
        AliveMetaDecision::NoOp
        | AliveMetaDecision::UploadNewToCloud
        | AliveMetaDecision::DeleteLocal => {
            out.skipped += 1;
        }
    }
}

pub(super) fn resolve_candidate_rel_path(
    full_cp: &str,
    monitor_prefix: &str,
    drive_name: &str,
) -> String {
    SyncCoordinator::strip_monitor_scope(full_cp, monitor_prefix).unwrap_or_else(|| {
        full_cp
            .trim_start_matches(&format!("/{}/", drive_name))
            .trim_start_matches('/')
            .to_string()
    })
}

pub(super) async fn plan_strm_and_metadata_ops(input: SyncPlanInput) -> Result<SyncPlanOutput> {
    let coord = input.coord.clone();
    run_blocking_fs_cancellable(
        &coord,
        BlockingFsTier::Bulk,
        "同步扫描与 STRM 写入",
        move |cancel| -> Result<SyncPlanOutput> {
            check_blocking_fs_cancelled(&cancel, "同步扫描与 STRM 写入")?;
            let filters = SyncFilterSets {
                strm_exts: parse_ext_set(&input.base_task.strm_exts),
                meta_exts: parse_ext_set(&input.base_task.meta_exts),
                upload_exts: parse_ext_set(&input.base_task.upload_meta_whitelist),
                exclude_kw: parse_keywords(&input.base_task.exclude_keywords),
                min_bytes: (input.base_task.min_video_size_mb as i64) * 1024 * 1024,
            };
            let mut plan_out = SyncPlanOutput {
                out: FmSyncSelectedResp {
                    dry_run: input.dry_run,
                    output_dir: path_to_display_slash(&input.out_root),
                    succeeded: 0,
                    failed: 0,
                    strm_created: 0,
                    strm_updated: 0,
                    meta_downloaded: 0,
                    meta_uploaded: 0,
                    skipped: 0,
                    messages: Vec::new(),
                    errors: Vec::new(),
                },
                events: Vec::new(),
                pending_dls: Vec::new(),
                pending_ups: Vec::new(),
            };

            let candidates = std::mem::take(&mut { input.candidates });
            let plan_ref = SyncPlanInput {
                candidates: Vec::new(),
                ..input
            };
            let mut validator = ScopedRootValidator::with_guards(
                &plan_ref.out_root,
                Some((*plan_ref.allowed_roots).clone()),
                plan_ref.coord.db.data_dir().map(Path::to_path_buf),
            )?;

            for (node, full_cp) in candidates {
                check_blocking_fs_cancelled(&cancel, "同步扫描与 STRM 写入")?;
                let rel = resolve_candidate_rel_path(
                    &full_cp,
                    &plan_ref.monitor_prefix,
                    &plan_ref.drive_name,
                );
                if is_excluded_by_keywords(&rel, &filters.exclude_kw)
                    || (plan_ref.base_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel))
                {
                    plan_out.out.skipped += 1;
                    continue;
                }
                let ext = file_ext_lower(&node.name);
                if filters.strm_exts.contains(&ext) {
                    process_strm_candidate(
                        &plan_ref,
                        &mut validator,
                        filters.min_bytes,
                        node,
                        full_cp,
                        &rel,
                        &mut plan_out.out,
                        &mut plan_out.events,
                    );
                } else if filters.meta_exts.contains(&ext) {
                    process_meta_candidate(
                        &plan_ref,
                        &mut validator,
                        &filters.upload_exts,
                        &ext,
                        node,
                        full_cp,
                        rel,
                        &mut plan_out,
                    );
                }
            }

            Ok(plan_out)
        },
    )
    .await
}
