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
