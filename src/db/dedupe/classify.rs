use super::types::{CandidateGroup, DuplicateMemberRow, MAX_RETURNED_GROUPS};
use crate::models::{DriveDuplicatesSummary, DuplicateNodeBrief, DuplicateSiblingGroup};
use std::collections::{HashMap, HashSet};

pub(super) fn compute_empty_dirs(
    dir_info: &HashMap<String, (String, String)>,
    file_bearing_parents: &[String],
) -> usize {
    // Active non-root directories with no active file anywhere in subtree.
    // Walking upward with a visited HashSet guarantees termination even on cyclic parent_id rows.
    let mut non_empty_dirs: HashSet<&str> = HashSet::with_capacity(file_bearing_parents.len());
    for start_parent in file_bearing_parents {
        let mut cur = start_parent.as_str();
        while !cur.is_empty() {
            let Some((parent_id, _)) = dir_info.get(cur) else {
                break;
            };
            if !non_empty_dirs.insert(cur) {
                break;
            }
            cur = parent_id.as_str();
        }
    }
    dir_info.len().saturating_sub(non_empty_dirs.len())
}

pub(super) fn classify_duplicate_groups(
    grouped: HashMap<(String, String, bool), Vec<DuplicateMemberRow>>,
    summary: &mut DriveDuplicatesSummary,
) -> Vec<CandidateGroup> {
    let mut candidates: Vec<CandidateGroup> = Vec::with_capacity(grouped.len());
    for ((parent_id, name, is_dir), members) in grouped {
        if members.len() <= 1 {
            continue;
        }
        let (conflict_kind, prio) = if is_dir {
            summary.duplicate_dir_groups += 1;
            ("dir_duplicate", 0u8)
        } else {
            let has_zero = members.iter().any(DuplicateMemberRow::is_zero_byte);
            if has_zero {
                summary.duplicate_file_zero_groups += 1;
                ("file_has_zero_byte", 2u8)
            } else {
                let first_size = members[0].size;
                let same_size = members.iter().all(|n| n.size == first_size);
                let first_md5 = members
                    .iter()
                    .map(|n| n.md5_checksum.as_str())
                    .find(|m| !m.is_empty())
                    .unwrap_or("");
                let same_md5 = first_md5.is_empty()
                    || members
                        .iter()
                        .all(|n| n.md5_checksum.is_empty() || n.md5_checksum == first_md5);
                if same_size && same_md5 {
                    summary.duplicate_file_identical_groups += 1;
                    ("file_identical", 3u8)
                } else {
                    summary.duplicate_file_mismatch_groups += 1;
                    ("file_size_mismatch", 1u8)
                }
            }
        };

        let count = members.len();
        candidates.push(CandidateGroup {
            parent_id,
            name,
            is_dir,
            conflict_kind,
            prio,
            count,
            parent_path: String::new(),
            members,
        });
    }
    summary.total_duplicate_groups = candidates.len();
    candidates
}

pub(super) fn prune_candidate_groups(candidates: &mut Vec<CandidateGroup>) {
    // When more than MAX_RETURNED_GROUPS exist, prune groups strictly below the
    // 500th (prio, count DESC) cutoff before resolving parent paths so we still
    // preserve exact tie-breaking by (parent_path, name) while bounding path lookups.
    if candidates.len() > MAX_RETURNED_GROUPS {
        candidates.select_nth_unstable_by(MAX_RETURNED_GROUPS - 1, |a, b| {
            a.prio.cmp(&b.prio).then_with(|| b.count.cmp(&a.count))
        });
        let cutoff_prio = candidates[MAX_RETURNED_GROUPS - 1].prio;
        let cutoff_count = candidates[MAX_RETURNED_GROUPS - 1].count;
        candidates.retain(|g| {
            g.prio
                .cmp(&cutoff_prio)
                .then_with(|| cutoff_count.cmp(&g.count))
                != std::cmp::Ordering::Greater
        });
    }
}

pub(super) fn assemble_duplicate_groups(
    drive_id: &str,
    candidates: Vec<CandidateGroup>,
    dir_child_counts: &HashMap<String, usize>,
) -> Vec<DuplicateSiblingGroup> {
    let mut out_groups: Vec<DuplicateSiblingGroup> = Vec::with_capacity(candidates.len());
    for mut group in candidates {
        if group.is_dir {
            group.members.sort_by(|a, b| {
                let ca = dir_child_counts.get(&a.id).copied().unwrap_or(0);
                let cb = dir_child_counts.get(&b.id).copied().unwrap_or(0);
                cb.cmp(&ca)
                    .then_with(|| b.modified_time.cmp(&a.modified_time))
                    .then_with(|| a.id.cmp(&b.id))
            });
        } else {
            group.members.sort_by(|a, b| {
                b.size
                    .cmp(&a.size)
                    .then_with(|| b.modified_time.cmp(&a.modified_time))
                    .then_with(|| a.id.cmp(&b.id))
            });
        }

        let node_ids: Vec<String> = group.members.iter().map(|n| n.id.clone()).collect();
        let briefs: Vec<DuplicateNodeBrief> = group
            .members
            .into_iter()
            .map(|n| {
                let child_count = if n.is_dir {
                    dir_child_counts.get(&n.id).copied().unwrap_or(0)
                } else {
                    0
                };
                DuplicateNodeBrief {
                    id: n.id,
                    size: n.size,
                    md5_checksum: n.md5_checksum,
                    modified_time: n.modified_time,
                    mime_type: n.mime_type,
                    child_count,
                }
            })
            .collect();

        out_groups.push(DuplicateSiblingGroup {
            drive_id: drive_id.to_string(),
            parent_id: group.parent_id,
            parent_path: group.parent_path,
            name: group.name,
            is_dir: group.is_dir,
            count: briefs.len(),
            node_ids,
            conflict_kind: group.conflict_kind.to_string(),
            nodes: briefs,
        });
    }
    out_groups
}
