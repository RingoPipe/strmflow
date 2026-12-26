use crate::models::GoogleAccount;
use std::collections::HashSet;

/// Counts distinct GCP / OAuth API quota projects represented by enabled accounts in a carrier.
/// Each GCP project gets an independent Drive API project quota (~200 QPS sustained).
pub fn count_distinct_projects(accounts: &[GoogleAccount]) -> usize {
    let mut projects = HashSet::new();
    for acc in accounts.iter().filter(|a| a.enabled) {
        if acc.is_service_account() {
            let pid = acc.sa_project_id.trim();
            if !pid.is_empty() {
                projects.insert(format!("gcp:{}", pid.to_ascii_lowercase()));
            } else if let Some(inferred) =
                super::super::extract_gcp_project_from_sa_email(&acc.email)
            {
                projects.insert(format!("gcp:{}", inferred.to_ascii_lowercase()));
            } else {
                projects.insert(format!("sa:{}", acc.id));
            }
        } else {
            let cid = acc.client_id.trim();
            if !cid.is_empty() {
                projects.insert(format!("oauth:{}", cid));
            } else {
                projects.insert(format!("oauth:{}", acc.id));
            }
        }
    }
    projects.len().max(1)
}

/// Empirically calibrated recommended tree-list (`files.list`) stream cap for a carrier.
/// - Single account (SA or OAuth): 16 streams (~10-11 QPS, <1% transient 403 over 60s).
/// - Multi-account pool: min(max(16, N*8), P*200, 512) respecting the 200 QPS/project sustained wall.
pub fn recommended_tree_stream_cap(n_accounts: usize, n_projects: usize) -> usize {
    let n = n_accounts.max(1);
    let p = n_projects.max(1);
    if n <= 1 {
        16
    } else {
        n.saturating_mul(8)
            .max(16)
            .min(p.saturating_mul(200))
            .min(512)
    }
}

/// Absolute safety upper bound when a user explicitly overrides the recommended tree stream cap.
pub fn hard_tree_stream_cap(n_accounts: usize) -> usize {
    if n_accounts <= 1 {
        36
    } else {
        512
    }
}

/// Empirically calibrated recommended metadata download (`alt=media`) stream cap.
/// Balances the lenient object-download API against local small-file write IOPS (128 streams/project sweet spot).
pub fn recommended_meta_download_stream_cap(n_accounts: usize, n_projects: usize) -> usize {
    let n = n_accounts.max(1);
    let p = n_projects.max(1);
    if n <= 1 {
        24
    } else {
        n.saturating_mul(8)
            .max(24)
            .min(p.saturating_mul(128))
            .min(256)
    }
}

/// Absolute safety upper bound when overriding metadata download stream cap.
pub fn hard_meta_download_stream_cap(n_accounts: usize) -> usize {
    if n_accounts <= 1 {
        48
    } else {
        320
    }
}

/// Auto-adaptive default metadata download streams within the effective cap.
pub fn auto_meta_download_streams(
    n_accounts: usize,
    n_projects: usize,
    cap_override: usize,
) -> usize {
    let hard = hard_meta_download_stream_cap(n_accounts);
    let cap = if cap_override > 0 {
        cap_override.clamp(1, hard)
    } else {
        recommended_meta_download_stream_cap(n_accounts, n_projects)
    };
    let base = match n_accounts {
        0 | 1 => 16,
        2..=10 => n_accounts.saturating_mul(6).min(48),
        _ => n_accounts.saturating_mul(4).min(96),
    };
    base.clamp(1, cap.max(1))
}

/// Empirically calibrated recommended cloud write/mutation stream cap.
/// Single writable account: 6 streams; multi-account pool caps at 12 streams (~7.5 ops/s Shared Drive write lock).
pub fn recommended_cloud_write_stream_cap(n_writable: usize) -> usize {
    if n_writable <= 1 {
        6
    } else {
        4usize.saturating_add(n_writable.saturating_mul(2)).min(12)
    }
}

/// Absolute safety upper bound when overriding cloud write stream cap.
pub fn hard_cloud_write_stream_cap(n_writable: usize) -> usize {
    if n_writable <= 1 {
        8
    } else {
        16
    }
}

/// Auto-adaptive default cloud write/mutation streams within the effective cap.
pub fn auto_cloud_write_streams(n_writable: usize, cap_override: usize) -> usize {
    let hard = hard_cloud_write_stream_cap(n_writable);
    let cap = if cap_override > 0 {
        cap_override.clamp(1, hard)
    } else {
        recommended_cloud_write_stream_cap(n_writable)
    };
    let base = match n_writable {
        0 | 1 => 4,
        2..=3 => 6,
        _ => 8,
    };
    base.clamp(1, cap.max(1))
}
