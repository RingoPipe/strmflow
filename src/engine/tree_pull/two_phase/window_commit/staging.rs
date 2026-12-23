use crate::engine::tree_pull::window_changes::{apply_window_changes_to_db, stage_window_changes};
use crate::engine::SyncCoordinator;
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::models::DriveRecord;
use anyhow::Result;

#[derive(Default)]
pub(super) struct WindowCommitState {
    pub(super) window_change_count: usize,
    pub(super) rclone_hints: Vec<RcloneRefreshHint>,
    pub(super) changed_paths: Vec<String>,
    pub(super) has_unresolved_delete: bool,
    pub(super) pending_window_token: Option<String>,
    pub(super) deferred_window_changes: Vec<DriveChangeEntry>,
}

fn next_window_token(new_token: &str, token_before: &str) -> Option<String> {
    (!new_token.is_empty() && new_token != token_before).then(|| new_token.to_string())
}

pub(super) async fn apply_or_stage_window_fetch_result(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    token_before: &str,
    defer_window_token: bool,
    window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
) -> Result<WindowCommitState> {
    let mut state = WindowCommitState::default();
    let (new_token, raw_window_changes) = match window_fetch_res {
        Ok(pair) => pair,
        Err(e) => {
            coord.emit_log(
                "WARN",
                "TreeSync",
                format!(
                    "网盘 '{}' 建树后置游标补齐暂未成功（将在下轮增量同步追平）: {}",
                    drive.drive_name, e
                ),
            );
            return Ok(state);
        }
    };

    if !raw_window_changes.is_empty() {
        let coalesced = SyncCoordinator::coalesce_raw_changes(raw_window_changes);
        state.window_change_count = coalesced.len();
        if defer_window_token {
            let preview_input = coalesced.clone();
            let (_overlay, hints, paths, unresolved_del) = coord
                .db
                .run_blocking(move |db| stage_window_changes(&db, preview_input))
                .await?;
            state.rclone_hints = hints;
            state.changed_paths = paths;
            state.has_unresolved_delete = unresolved_del;
            state.deferred_window_changes = coalesced;
            state.pending_window_token = next_window_token(&new_token, token_before);
        } else {
            let token_to_commit_owned = next_window_token(&new_token, token_before);
            let drive_id_owned = drive.drive_id.clone();
            let (hints, paths, unresolved_del) = coord
                .db
                .run_blocking_write(move |db| {
                    apply_window_changes_to_db(
                        &db,
                        &drive_id_owned,
                        coalesced,
                        token_to_commit_owned.as_deref(),
                    )
                })
                .await?;
            state.rclone_hints = hints;
            state.changed_paths = paths;
            state.has_unresolved_delete = unresolved_del;
        }
    } else if let Some(advanced_token) = next_window_token(&new_token, token_before) {
        if defer_window_token {
            state.pending_window_token = Some(advanced_token);
        } else {
            coord
                .db
                .refresh_drive_stats_and_token(&drive.drive_id, &advanced_token)
                .await?;
        }
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::next_window_token;

    #[test]
    fn next_window_token_ignores_empty_or_unchanged_tokens() {
        assert_eq!(next_window_token("", "tok_1"), None);
        assert_eq!(next_window_token("tok_1", "tok_1"), None);
        assert_eq!(
            next_window_token("tok_2", "tok_1"),
            Some("tok_2".to_string())
        );
    }
}
