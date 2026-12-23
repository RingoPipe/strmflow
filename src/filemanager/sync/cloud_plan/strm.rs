use super::super::super::security::path_to_display_slash;
use super::{SyncCandidate, SyncPlanInput, SyncPlanOutput};
use crate::models::DownstreamChangeEvent;
use crate::strm::{
    build_strm_content, write_strm_if_changed, ScopedRootValidator, StrmWriteOutcome,
};

pub(super) fn process_strm_candidate(
    input: &SyncPlanInput,
    validator: &mut ScopedRootValidator,
    min_bytes: i64,
    candidate: SyncCandidate,
    plan_out: &mut SyncPlanOutput,
) {
    let SyncCandidate { node, full_cp, rel } = candidate;
    let out = &mut plan_out.out;
    let events = &mut plan_out.events;
    if node.size > 0 && node.size < min_bytes {
        out.skipped += 1;
        return;
    }
    let sp = match validator.target_strm_path(&rel) {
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
    let link = build_strm_content(&input.base_task, &full_cp, &rel);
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
