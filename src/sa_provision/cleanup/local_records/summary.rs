use crate::models::{SaCleanupReport, SaProvisionStepLog};

pub(super) struct LocalCleanupSummary {
    pub(super) retained_blocked: usize,
    pub(super) local_delete_failed: bool,
    pub(super) pool_skipped_due_to_upstream: bool,
    pub(super) pool_skipped_due_to_local_error: bool,
    pub(super) pool_delete_failed: bool,
}

pub(super) fn record_local_cleanup_stage_step(
    dry_run: bool,
    summary: &LocalCleanupSummary,
    report: &mut SaCleanupReport,
) {
    let skipped_due_to_upstream =
        summary.retained_blocked > 0 || summary.pool_skipped_due_to_upstream;
    let stage_ok =
        !summary.local_delete_failed && !summary.pool_delete_failed && !skipped_due_to_upstream;
    let skip_note = if skipped_due_to_upstream {
        format!(
            "（因前置云端清理失败，已保留 {} 个本地 SA{}）",
            summary.retained_blocked,
            if summary.pool_skipped_due_to_upstream {
                "并跳过删除该号池"
            } else {
                ""
            }
        )
    } else if summary.pool_skipped_due_to_local_error {
        "（因删除本地 SA 失败，已跳过删除该号池）".to_string()
    } else {
        String::new()
    };

    report.steps.push(SaProvisionStepLog {
        stage: "local_cleanup".into(),
        ok: stage_ok,
        message: if dry_run {
            format!(
                "本地清理预览：待删本地 SA {} 个{}（已自动跳过被其他号池或网盘主账号引用的记录）{}",
                report.local_sas_matched,
                if report.pool_will_delete {
                    " + 删除该号池"
                } else {
                    ""
                },
                skip_note
            )
        } else {
            format!(
                "本地清理完成：已删本地 SA {} 个{}{}",
                report.local_sas_deleted,
                if report.pool_deleted {
                    " + 已删除该号池"
                } else {
                    ""
                },
                skip_note
            )
        },
    });
}

#[cfg(test)]
mod tests {
    use super::{record_local_cleanup_stage_step, LocalCleanupSummary};
    use crate::models::SaCleanupReport;

    #[test]
    fn test_record_local_cleanup_stage_step_variants() {
        let mut dry_rep = SaCleanupReport {
            local_sas_matched: 3,
            pool_will_delete: true,
            ..Default::default()
        };
        record_local_cleanup_stage_step(
            true,
            &LocalCleanupSummary {
                retained_blocked: 0,
                local_delete_failed: false,
                pool_skipped_due_to_upstream: false,
                pool_skipped_due_to_local_error: false,
                pool_delete_failed: false,
            },
            &mut dry_rep,
        );
        assert!(dry_rep.steps[0].ok);
        assert!(dry_rep.steps[0].message.contains("预览"));
        assert!(dry_rep.steps[0].message.contains("+ 删除该号池"));

        let mut upstream_rep = SaCleanupReport {
            local_sas_deleted: 1,
            pool_deleted: false,
            ..Default::default()
        };
        record_local_cleanup_stage_step(
            false,
            &LocalCleanupSummary {
                retained_blocked: 2,
                local_delete_failed: false,
                pool_skipped_due_to_upstream: true,
                pool_skipped_due_to_local_error: false,
                pool_delete_failed: false,
            },
            &mut upstream_rep,
        );
        assert!(!upstream_rep.steps[0].ok);
        assert!(upstream_rep.steps[0]
            .message
            .contains("已保留 2 个本地 SA并跳过删除该号池"));

        let mut local_err_rep = SaCleanupReport::default();
        record_local_cleanup_stage_step(
            false,
            &LocalCleanupSummary {
                retained_blocked: 0,
                local_delete_failed: true,
                pool_skipped_due_to_upstream: false,
                pool_skipped_due_to_local_error: true,
                pool_delete_failed: false,
            },
            &mut local_err_rep,
        );
        assert!(!local_err_rep.steps[0].ok);
        assert!(local_err_rep.steps[0]
            .message
            .contains("因删除本地 SA 失败"));
    }
}
