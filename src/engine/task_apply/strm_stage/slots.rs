use super::super::super::MAX_SAMPLE_ACTIONS;
use super::super::state::CandidateEventSlot;
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};
use crate::strm::StrmWriteOutcome;
use std::path::PathBuf;

pub(in super::super) fn resolve_strm_candidate_slots(
    candidate_events: &mut Vec<CandidateEventSlot>,
    mut strm_events: Vec<Option<DownstreamChangeEvent>>,
) {
    let existing = std::mem::take(candidate_events);
    for slot in existing {
        match slot {
            CandidateEventSlot::PendingStrm(idx) => {
                if let Some(ev) = strm_events.get_mut(idx).and_then(Option::take) {
                    candidate_events.push(CandidateEventSlot::Ready(ev));
                }
            }
            other => candidate_events.push(other),
        }
    }
}

pub(in super::super) fn record_strm_write_outcome(
    outcome: StrmWriteOutcome,
    full_cp: String,
    rel_path: String,
    strm_path: PathBuf,
    file_size: i64,
    stats: &mut SyncExecutionStats,
    candidate_events: &mut Vec<CandidateEventSlot>,
) {
    match outcome {
        StrmWriteOutcome::Created => {
            stats.strm_created += 1;
            if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                stats.sample_actions.push(format!("[+STRM] {}", rel_path));
            }
            candidate_events.push(CandidateEventSlot::Ready(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: full_cp,
                local_path: strm_path.to_string_lossy().to_string(),
                file_size,
            }));
        }
        StrmWriteOutcome::Updated => {
            stats.strm_updated += 1;
            if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                stats.sample_actions.push(format!("[~STRM] {}", rel_path));
            }
            candidate_events.push(CandidateEventSlot::Ready(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: full_cp,
                local_path: strm_path.to_string_lossy().to_string(),
                file_size,
            }));
        }
        StrmWriteOutcome::Unchanged => {}
    }
}

pub(in super::super) fn resolve_meta_candidate_slots(
    candidate_events: &mut Vec<CandidateEventSlot>,
    mut meta_events: Vec<Option<DownstreamChangeEvent>>,
) {
    let existing = std::mem::take(candidate_events);
    for slot in existing {
        match slot {
            CandidateEventSlot::PendingMeta(idx) => {
                if let Some(ev) = meta_events.get_mut(idx).and_then(Option::take) {
                    candidate_events.push(CandidateEventSlot::Ready(ev));
                }
            }
            other => candidate_events.push(other),
        }
    }
}
