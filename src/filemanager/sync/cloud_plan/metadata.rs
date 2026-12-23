use super::super::super::security::path_to_display_slash;
use super::{SyncCandidate, SyncPlanInput, SyncPlanOutput};
#[cfg(test)]
use crate::metadata::compute_file_md5;
use crate::metadata::{
    evaluate_cloud_alive_metadata, is_stream_tech_cache, AliveMetaDecision, CloudAliveMetaInput,
};
use crate::metadata_transfer::{MetaDownloadItem, MetaUploadItem};
#[cfg(test)]
use crate::models::CloudNode;
use crate::models::MetaDownloadSource;
use crate::strm::ScopedRootValidator;
use std::collections::HashSet;
#[cfg(test)]
use std::path::Path;

#[cfg(test)]
pub(in super::super) fn check_local_meta_same_content(dst: &Path, node: &CloudNode) -> bool {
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

pub(super) fn process_meta_candidate(
    input: &SyncPlanInput,
    validator: &mut ScopedRootValidator,
    upload_exts: &HashSet<String>,
    ext: &str,
    candidate: SyncCandidate,
    plan_out: &mut SyncPlanOutput,
) {
    let SyncCandidate { node, full_cp, rel } = candidate;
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
