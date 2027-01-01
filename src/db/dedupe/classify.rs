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
            summary.duplicate_dir_groups = summary.duplicate_dir_groups.saturating_add(1);
            ("dir_duplicate", 0u8)
        } else {
            let has_zero = members.iter().any(DuplicateMemberRow::is_zero_byte);
            if has_zero {
                summary.duplicate_file_zero_groups =
                    summary.duplicate_file_zero_groups.saturating_add(1);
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
                    summary.duplicate_file_identical_groups =
                        summary.duplicate_file_identical_groups.saturating_add(1);
                    ("file_identical", 3u8)
                } else {
                    summary.duplicate_file_mismatch_groups =
                        summary.duplicate_file_mismatch_groups.saturating_add(1);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_member(
        id: &str,
        is_dir: bool,
        size: i64,
        md5: &str,
        modified_time: i64,
    ) -> DuplicateMemberRow {
        DuplicateMemberRow {
            id: id.to_string(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".to_string()
            } else {
                "video/x-matroska".to_string()
            },
            is_dir,
            size,
            md5_checksum: md5.to_string(),
            modified_time,
            shortcut_target_id: String::new(),
        }
    }

    #[test]
    fn compute_empty_dirs_handles_empty_chains_cycles_and_orphans() {
        let empty_map: HashMap<String, (String, String)> = HashMap::new();
        assert_eq!(compute_empty_dirs(&empty_map, &[]), 0);
        assert_eq!(
            compute_empty_dirs(&empty_map, &["orphan".to_string(), String::new()]),
            0
        );

        let mut dirs = HashMap::new();
        dirs.insert("a".to_string(), ("root".to_string(), "A".to_string()));
        dirs.insert("b".to_string(), ("a".to_string(), "B".to_string()));
        dirs.insert("c".to_string(), ("b".to_string(), "C".to_string()));
        dirs.insert(
            "empty_leaf".to_string(),
            ("a".to_string(), "Empty".to_string()),
        );
        dirs.insert("cyc1".to_string(), ("cyc2".to_string(), "C1".to_string()));
        dirs.insert("cyc2".to_string(), ("cyc1".to_string(), "C2".to_string()));
        dirs.insert(
            "cyc_empty_1".to_string(),
            ("cyc_empty_2".to_string(), "CE1".to_string()),
        );
        dirs.insert(
            "cyc_empty_2".to_string(),
            ("cyc_empty_1".to_string(), "CE2".to_string()),
        );

        // File in c marks c, b, a non-empty; file in cyc1 marks cyc1 and cyc2 non-empty without looping.
        // Remaining empty dirs: empty_leaf, cyc_empty_1, cyc_empty_2.
        let empty_count = compute_empty_dirs(
            &dirs,
            &[
                "c".to_string(),
                "cyc1".to_string(),
                "missing_parent".to_string(),
                String::new(),
            ],
        );
        assert_eq!(empty_count, 3);
    }

    #[test]
    fn classify_duplicate_groups_handles_singletons_and_all_conflict_kinds() {
        let mut grouped: HashMap<(String, String, bool), Vec<DuplicateMemberRow>> = HashMap::new();
        grouped.insert(
            ("p1".to_string(), "singleton.mkv".to_string(), false),
            vec![make_member("s1", false, 100, "m1", 1)],
        );
        grouped.insert(
            ("p1".to_string(), "Season".to_string(), true),
            vec![
                make_member("d1", true, 0, "", 1),
                make_member("d2", true, 0, "", 2),
            ],
        );
        grouped.insert(
            ("p1".to_string(), "zero_mix.mkv".to_string(), false),
            vec![
                make_member("z1", false, 0, "", 1),
                make_member("z2", false, 500, "m2", 2),
            ],
        );
        grouped.insert(
            ("p1".to_string(), "same_empty_md5.mkv".to_string(), false),
            vec![
                make_member("i1", false, 500, "", 1),
                make_member("i2", false, 500, "abc", 2),
                make_member("i3", false, 500, "abc", 3),
            ],
        );
        grouped.insert(
            ("p1".to_string(), "diff_md5.mkv".to_string(), false),
            vec![
                make_member("m1", false, 500, "abc", 1),
                make_member("m2", false, 500, "def", 2),
            ],
        );
        grouped.insert(
            ("p1".to_string(), "diff_size.mkv".to_string(), false),
            vec![
                make_member("sz1", false, 500, "abc", 1),
                make_member("sz2", false, 600, "abc", 2),
            ],
        );

        let mut summary = DriveDuplicatesSummary::default();
        let candidates = classify_duplicate_groups(grouped, &mut summary);

        assert_eq!(summary.total_duplicate_groups, 5);
        assert_eq!(summary.duplicate_dir_groups, 1);
        assert_eq!(summary.duplicate_file_zero_groups, 1);
        assert_eq!(summary.duplicate_file_identical_groups, 1);
        assert_eq!(summary.duplicate_file_mismatch_groups, 2);
        assert_eq!(candidates.len(), 5);

        let by_name: HashMap<&str, (&str, u8)> = candidates
            .iter()
            .map(|c| (c.name.as_str(), (c.conflict_kind, c.prio)))
            .collect();
        assert_eq!(by_name["Season"], ("dir_duplicate", 0));
        assert_eq!(by_name["diff_md5.mkv"], ("file_size_mismatch", 1));
        assert_eq!(by_name["diff_size.mkv"], ("file_size_mismatch", 1));
        assert_eq!(by_name["zero_mix.mkv"], ("file_has_zero_byte", 2));
        assert_eq!(by_name["same_empty_md5.mkv"], ("file_identical", 3));
    }

    #[test]
    fn prune_candidate_groups_keeps_cutoff_ties_and_drops_strictly_lower_priority() {
        let make_candidate = |name: String, prio: u8, count: usize| CandidateGroup {
            parent_id: "p".to_string(),
            name,
            is_dir: prio == 0,
            conflict_kind: "file_identical",
            prio,
            count,
            parent_path: String::new(),
            members: Vec::new(),
        };

        let mut small = vec![make_candidate("a".to_string(), 0, 2)];
        prune_candidate_groups(&mut small);
        assert_eq!(small.len(), 1);

        // 498 top-priority groups + 5 tied at (prio=1, count=3) + 10 strictly worse (prio=2, count=2).
        let mut large = Vec::new();
        for i in 0..498 {
            large.push(make_candidate(format!("top_{i}"), 0, 4));
        }
        for i in 0..5 {
            large.push(make_candidate(format!("tie_{i}"), 1, 3));
        }
        for i in 0..10 {
            large.push(make_candidate(format!("drop_{i}"), 2, 2));
        }

        prune_candidate_groups(&mut large);
        assert_eq!(large.len(), 498 + 5);
        assert!(large.iter().all(|g| g.prio <= 1));
        assert!(large.iter().filter(|g| g.prio == 1).count() == 5);
    }

    #[test]
    fn assemble_duplicate_groups_sorts_dir_and_file_members_deterministically() {
        let mut child_counts = HashMap::new();
        child_counts.insert("d_many".to_string(), 10);
        child_counts.insert("d_tie_old".to_string(), 2);
        child_counts.insert("d_tie_new_b".to_string(), 2);
        child_counts.insert("d_tie_new_a".to_string(), 2);
        // Even if a file id appears in child_counts, assembled file briefs must report 0.
        child_counts.insert("f_big".to_string(), 99);

        let candidates = vec![
            CandidateGroup {
                parent_id: "p1".to_string(),
                name: "DirDup".to_string(),
                is_dir: true,
                conflict_kind: "dir_duplicate",
                prio: 0,
                count: 4,
                parent_path: "/Root".to_string(),
                members: vec![
                    make_member("d_tie_old", true, 0, "", 100),
                    make_member("d_tie_new_b", true, 0, "", 200),
                    make_member("d_many", true, 0, "", 50),
                    make_member("d_tie_new_a", true, 0, "", 200),
                ],
            },
            CandidateGroup {
                parent_id: "p1".to_string(),
                name: "FileDup.mkv".to_string(),
                is_dir: false,
                conflict_kind: "file_size_mismatch",
                prio: 1,
                count: 4,
                parent_path: "/Root".to_string(),
                members: vec![
                    make_member("f_small", false, 100, "m1", 500),
                    make_member("f_tie_b", false, 500, "m2", 300),
                    make_member("f_big", false, 900, "m3", 100),
                    make_member("f_tie_a", false, 500, "m4", 300),
                ],
            },
        ];

        let groups = assemble_duplicate_groups("drv1", candidates, &child_counts);
        assert_eq!(groups.len(), 2);

        assert_eq!(
            groups[0].node_ids,
            vec!["d_many", "d_tie_new_a", "d_tie_new_b", "d_tie_old"]
        );
        assert_eq!(groups[0].count, 4);
        assert_eq!(groups[0].nodes[0].child_count, 10);
        assert_eq!(groups[0].nodes[1].child_count, 2);

        assert_eq!(
            groups[1].node_ids,
            vec!["f_big", "f_tie_a", "f_tie_b", "f_small"]
        );
        assert_eq!(groups[1].count, 4);
        assert!(groups[1].nodes.iter().all(|n| n.child_count == 0));
    }
}
