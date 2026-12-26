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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_event(kind: &str, name: &str) -> DownstreamChangeEvent {
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: kind.into(),
            is_dir: false,
            cloud_rel_path: format!("/Movies/{name}"),
            local_path: format!("/strm/{name}"),
            file_size: 42,
        }
    }

    #[test]
    fn resolve_strm_and_meta_slots_preserve_order_and_drop_missing() {
        let mut slots = vec![
            CandidateEventSlot::Ready(sample_event("folder", "dir")),
            CandidateEventSlot::PendingStrm(0),
            CandidateEventSlot::PendingMeta(1),
            CandidateEventSlot::PendingStrm(1),
            CandidateEventSlot::PendingStrm(99),
            CandidateEventSlot::PendingMeta(0),
            CandidateEventSlot::PendingMeta(99),
        ];

        resolve_strm_candidate_slots(&mut slots, vec![Some(sample_event("strm", "a.strm")), None]);
        resolve_meta_candidate_slots(
            &mut slots,
            vec![None, Some(sample_event("metadata", "b.nfo"))],
        );

        let paths: Vec<String> = slots
            .into_iter()
            .map(|s| match s {
                CandidateEventSlot::Ready(ev) => ev.local_path,
                _ => panic!("all pending slots should be resolved or dropped"),
            })
            .collect();
        assert_eq!(paths, vec!["/strm/dir", "/strm/a.strm", "/strm/b.nfo"]);
    }

    #[test]
    fn record_strm_write_outcome_handles_created_updated_and_unchanged() {
        let mut stats = SyncExecutionStats::default();
        let mut events = Vec::new();

        record_strm_write_outcome(
            StrmWriteOutcome::Created,
            "/Movies/a.mkv".into(),
            "a.mkv".into(),
            PathBuf::from("/strm/a.strm"),
            100,
            &mut stats,
            &mut events,
        );
        record_strm_write_outcome(
            StrmWriteOutcome::Updated,
            "/Movies/b.mkv".into(),
            "b.mkv".into(),
            PathBuf::from("/strm/b.strm"),
            200,
            &mut stats,
            &mut events,
        );
        record_strm_write_outcome(
            StrmWriteOutcome::Unchanged,
            "/Movies/c.mkv".into(),
            "c.mkv".into(),
            PathBuf::from("/strm/c.strm"),
            300,
            &mut stats,
            &mut events,
        );

        assert_eq!(stats.strm_created, 1);
        assert_eq!(stats.strm_updated, 1);
        assert_eq!(stats.sample_actions, vec!["[+STRM] a.mkv", "[~STRM] b.mkv"]);
        assert_eq!(events.len(), 2);
    }
}
