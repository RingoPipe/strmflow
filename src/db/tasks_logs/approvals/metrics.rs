use crate::models::ApprovalBatchKind;

#[derive(serde::Deserialize)]
struct PendingApprovalKindRow {
    #[serde(default)]
    kind: ApprovalBatchKind,
}

pub(crate) fn count_pending_approvals_by_kind_on_conn(
    conn: &rusqlite::Connection,
) -> (usize, usize) {
    let mut delete_batches = 0usize;
    let mut oversized_meta_batches = 0usize;
    let Ok(mut stmt) = conn.prepare("SELECT json FROM pending_approvals") else {
        return (0, 0);
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
        return (0, 0);
    };
    for raw in rows.flatten() {
        if let Ok(parsed) = serde_json::from_str::<PendingApprovalKindRow>(&raw) {
            match parsed.kind {
                ApprovalBatchKind::DeleteCircuitBreaker => delete_batches += 1,
                ApprovalBatchKind::OversizedMeta => oversized_meta_batches += 1,
                ApprovalBatchKind::MediaMigration => {}
            }
        }
    }
    (delete_batches, oversized_meta_batches)
}

pub(crate) fn refresh_pending_approval_metrics_on_conn(conn: &rusqlite::Connection) {
    let (delete_batches, oversized_meta_batches) = count_pending_approvals_by_kind_on_conn(conn);
    crate::metrics::set_pending_approval_batches(delete_batches);
    crate::metrics::set_pending_oversized_meta_batches(oversized_meta_batches);
}
