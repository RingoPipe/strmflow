use super::super::super::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use super::super::super::security::path_to_display_slash;
use super::super::super::types::FmSyncSelectedResp;
use super::filters::{resolve_candidate_rel_path, SyncFilterSets};
use super::metadata::process_meta_candidate;
use super::strm::process_strm_candidate;
use super::{SyncCandidate, SyncPlanInput, SyncPlanOutput};
use crate::strm::{file_ext_lower, ScopedRootValidator};
use anyhow::Result;
use std::path::Path;

pub(in super::super) async fn plan_strm_and_metadata_ops(
    input: SyncPlanInput,
) -> Result<SyncPlanOutput> {
    let coord = input.coord.clone();
    run_blocking_fs_cancellable(
        &coord,
        BlockingFsTier::Bulk,
        "同步扫描与 STRM 写入",
        move |cancel| -> Result<SyncPlanOutput> {
            check_blocking_fs_cancelled(&cancel, "同步扫描与 STRM 写入")?;
            let filters = SyncFilterSets::from_task(&input.base_task);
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
                if filters.is_excluded(&rel, plan_ref.base_task.skip_bdmv_fragments) {
                    plan_out.out.skipped += 1;
                    continue;
                }
                let ext = file_ext_lower(&node.name);
                if filters.strm_exts.contains(&ext) {
                    process_strm_candidate(
                        &plan_ref,
                        &mut validator,
                        filters.min_bytes,
                        SyncCandidate { node, full_cp, rel },
                        &mut plan_out,
                    );
                } else if filters.meta_exts.contains(&ext) {
                    process_meta_candidate(
                        &plan_ref,
                        &mut validator,
                        &filters.upload_exts,
                        &ext,
                        SyncCandidate { node, full_cp, rel },
                        &mut plan_out,
                    );
                }
            }

            Ok(plan_out)
        },
    )
    .await
}
