use crate::models::SyncExecutionStats;
use anyhow::{bail, Result};

pub(super) fn dry_run_suffix(dry_run: bool) -> &'static str {
    if dry_run {
        " [演练]"
    } else {
        ""
    }
}

pub(super) fn ensure_sync_reports_ok(summary: &str, reps: &[SyncExecutionStats]) -> Result<()> {
    let total_errors: usize = reps.iter().map(|r| r.errors.len()).sum();
    let first_error = reps.iter().flat_map(|r| r.errors.iter()).next();
    let circuit_breaker_triggered = reps.iter().any(|r| r.circuit_breaker_triggered);

    match (circuit_breaker_triggered, first_error) {
        (false, None) => Ok(()),
        (false, Some(err)) => bail!("{}（错误 {} 条：{}）", summary, total_errors, err),
        (true, None) => bail!("{}（触发删除熔断保护，等待人工审批）", summary),
        (true, Some(err)) => bail!(
            "{}（触发删除熔断保护；错误 {} 条：{}）",
            summary,
            total_errors,
            err
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_stats(errors: Vec<&str>, circuit_breaker_triggered: bool) -> SyncExecutionStats {
        SyncExecutionStats {
            errors: errors.into_iter().map(String::from).collect(),
            circuit_breaker_triggered,
            ..Default::default()
        }
    }

    #[test]
    fn test_dry_run_suffix() {
        assert_eq!(dry_run_suffix(true), " [演练]");
        assert_eq!(dry_run_suffix(false), "");
    }

    #[test]
    fn test_ensure_sync_reports_ok_all_matrix_branches() {
        assert!(ensure_sync_reports_ok("同步完成", &[]).is_ok());
        assert!(ensure_sync_reports_ok("同步完成", &[mk_stats(vec![], false)]).is_ok());

        let err_only = ensure_sync_reports_ok(
            "同步完成",
            &[mk_stats(vec!["err1"], false), mk_stats(vec!["err2"], false)],
        )
        .unwrap_err()
        .to_string();
        assert_eq!(err_only, "同步完成（错误 2 条：err1）");

        let cb_only = ensure_sync_reports_ok("同步完成", &[mk_stats(vec![], true)])
            .unwrap_err()
            .to_string();
        assert_eq!(cb_only, "同步完成（触发删除熔断保护，等待人工审批）");

        let cb_and_err = ensure_sync_reports_ok(
            "同步完成",
            &[
                mk_stats(vec![], true),
                mk_stats(vec!["disk full", "io"], false),
            ],
        )
        .unwrap_err()
        .to_string();
        assert_eq!(
            cb_and_err,
            "同步完成（触发删除熔断保护；错误 2 条：disk full）"
        );
    }
}
