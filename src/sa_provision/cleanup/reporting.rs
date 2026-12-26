use crate::models::{AccountPool, SaCleanupReport, SaCleanupReq};
use crate::sa_provision::{SaProvisionJobGuard, SaProvisionService};
use std::time::Instant;

pub(super) fn init_cleanup_report(
    req: &SaCleanupReq,
    ge_trimmed: &str,
    is_free_group: bool,
) -> SaCleanupReport {
    SaCleanupReport {
        dry_run: req.dry_run,
        is_free_google_group: is_free_group,
        free_group_manage_url: if is_free_group {
            crate::gdrive::free_google_group_manage_url(ge_trimmed)
        } else {
            String::new()
        },
        org_group_email: ge_trimmed.to_string(),
        ..Default::default()
    }
}

pub(super) fn compute_cleanup_totals(report: &mut SaCleanupReport) {
    report.total_matched = report
        .drive_matched
        .saturating_add(report.org_group_members_matched)
        .saturating_add(usize::from(report.org_group_will_delete))
        .saturating_add(report.gcp_sas_matched)
        .saturating_add(report.local_sas_matched)
        .saturating_add(usize::from(report.pool_will_delete));
    report.total_executed = report
        .drive_revoked
        .saturating_add(report.org_group_members_removed)
        .saturating_add(usize::from(report.org_group_deleted))
        .saturating_add(report.gcp_sas_deleted)
        .saturating_add(report.local_sas_deleted)
        .saturating_add(usize::from(report.pool_deleted));
}

pub(super) fn format_cleanup_summary(report: &SaCleanupReport) -> String {
    format!(
        "全链路清理结束：网盘收回 {}/{}，群组移出 {}/{}{}，GCP SA 删除 {}/{}，本地 SA 删除 {}/{}{}，错误 {} 条，耗时 {:.1}s",
        report.drive_revoked,
        report.drive_matched,
        report.org_group_members_removed,
        report.org_group_members_matched,
        if report.org_group_deleted {
            " +删群"
        } else {
            ""
        },
        report.gcp_sas_deleted,
        report.gcp_sas_matched,
        report.local_sas_deleted,
        report.local_sas_matched,
        if report.pool_deleted { " +删池" } else { "" },
        report.errors.len(),
        report.duration_ms as f64 / 1000.0
    )
}

impl SaProvisionService {
    pub(super) fn begin_cleanup_job(
        &self,
        req: &SaCleanupReq,
        pool_opt: Option<&AccountPool>,
    ) -> Option<SaProvisionJobGuard> {
        if req.dry_run {
            return None;
        }
        let target_label = pool_opt
            .map(|p| p.name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "SA 清理任务".to_string());
        let target_id = if req.pool_id.trim().is_empty() {
            "sa-cleanup"
        } else {
            req.pool_id.trim()
        };
        Some(self.begin_job(
            "sa_cleanup",
            target_id,
            &target_label,
            "全链路清理 SA / 授权 / 群组",
            "正在按序安全清理选中目标...",
        ))
    }

    pub(super) fn finalize_cleanup_report(
        &self,
        dry_run: bool,
        t0: Instant,
        report: &mut SaCleanupReport,
    ) {
        compute_cleanup_totals(report);
        report.duration_ms = t0.elapsed().as_millis();

        if !dry_run {
            self.emit_log(
                if report.errors.is_empty() {
                    "SUCCESS"
                } else {
                    "WARN"
                },
                "AutoSA",
                format_cleanup_summary(report),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_cleanup_totals, format_cleanup_summary, init_cleanup_report};
    use crate::models::{SaCleanupReport, SaCleanupReq};

    #[test]
    fn test_init_cleanup_report_sets_free_group_metadata() {
        let req: SaCleanupReq = serde_json::from_str(r#"{"dry_run": true}"#)
            .expect("JSON deserializes to SaCleanupReq");
        let free_rep = init_cleanup_report(&req, "team@googlegroups.com", true);
        assert!(free_rep.dry_run);
        assert!(free_rep.is_free_google_group);
        assert!(!free_rep.free_group_manage_url.is_empty());
        assert_eq!(free_rep.org_group_email, "team@googlegroups.com");

        let org_rep = init_cleanup_report(&req, "team@example.com", false);
        assert!(!org_rep.is_free_google_group);
        assert!(org_rep.free_group_manage_url.is_empty());
        assert_eq!(org_rep.org_group_email, "team@example.com");
    }

    #[test]
    fn test_compute_cleanup_totals_and_summary_formatting() {
        let mut rep = SaCleanupReport {
            drive_matched: 3,
            drive_revoked: 2,
            org_group_members_matched: 4,
            org_group_members_removed: 4,
            org_group_will_delete: true,
            org_group_deleted: true,
            gcp_sas_matched: 2,
            gcp_sas_deleted: 1,
            local_sas_matched: 2,
            local_sas_deleted: 2,
            pool_will_delete: true,
            pool_deleted: false,
            errors: vec!["one error".into()],
            duration_ms: 1500,
            ..Default::default()
        };
        compute_cleanup_totals(&mut rep);
        assert_eq!(rep.total_matched, 3 + 4 + 1 + 2 + 2 + 1);
        assert_eq!(rep.total_executed, 2 + 4 + 1 + 1 + 2);

        let summary = format_cleanup_summary(&rep);
        assert!(summary.contains("网盘收回 2/3"));
        assert!(summary.contains("群组移出 4/4 +删群"));
        assert!(summary.contains("GCP SA 删除 1/2"));
        assert!(summary.contains("本地 SA 删除 2/2"));
        assert!(!summary.contains("+删池"));
        assert!(summary.contains("错误 1 条"));
        assert!(summary.contains("耗时 1.5s"));
    }
}
