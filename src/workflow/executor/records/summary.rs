use crate::models::WorkflowNodeRun;

pub(super) fn compute_final_status_and_summary(
    ordered_runs: &[WorkflowNodeRun],
    duration_ms: u128,
    was_cancelled: bool,
) -> (String, String) {
    let failed_cnt = ordered_runs.iter().filter(|r| r.status == "failed").count();
    let success_cnt = ordered_runs
        .iter()
        .filter(|r| r.status == "success")
        .count();
    let skipped_cnt = ordered_runs
        .iter()
        .filter(|r| r.status == "skipped")
        .count();
    let cancelled_cnt = ordered_runs
        .iter()
        .filter(|r| r.status == "cancelled")
        .count();

    let status = if was_cancelled || cancelled_cnt > 0 {
        "cancelled"
    } else if failed_cnt == 0 {
        "success"
    } else if success_cnt > 0 {
        "partial"
    } else {
        "failed"
    }
    .to_string();

    let summary = if status == "cancelled" {
        format!(
            "已取消（成功 {} / 失败 {} / 取消 {} / 跳过 {}，{}ms）",
            success_cnt, failed_cnt, cancelled_cnt, skipped_cnt, duration_ms
        )
    } else {
        format!(
            "成功 {} / 失败 {} / 跳过 {}（{}ms）",
            success_cnt, failed_cnt, skipped_cnt, duration_ms
        )
    };

    (status, summary)
}
