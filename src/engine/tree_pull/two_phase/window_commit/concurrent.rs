use super::super::helpers::replace_drive_tree_and_checkpoint;
use super::tree_window::commit_tree_pull_window_locked;
use crate::engine::tree_pull::TreeRebuildOutcome;
use crate::engine::SyncCoordinator;
use crate::gdrive::DriveChangeEntry;
use crate::models::{CloudNode, DriveRecord};
use anyhow::{bail, Result};
use std::time::Instant;

pub(in crate::engine::tree_pull::two_phase) struct ConcurrentWindowCommitParams<'a> {
    pub(in crate::engine::tree_pull::two_phase) job_id: &'a str,
    pub(in crate::engine::tree_pull::two_phase) t0: Instant,
    pub(in crate::engine::tree_pull::two_phase) token_before: &'a str,
    pub(in crate::engine::tree_pull::two_phase) changed_during_1b: bool,
    pub(in crate::engine::tree_pull::two_phase) window_fetch_res:
        Result<(String, Vec<DriveChangeEntry>)>,
}

fn resolve_safe_window_token(
    win_token: String,
    token_before: &str,
    base_commit_token: &str,
) -> String {
    if win_token.is_empty() || win_token == token_before {
        base_commit_token.to_string()
    } else {
        win_token
    }
}

/// Data-integrity invariant: never commit `replace_drive_tree(nodes @ token_before)` with
/// `start_page_token = T_adv > token_before` unless `[token_before -> T_win >= T_adv]` is
/// atomically applied into `gd_nodes` under THIS same `drive_locks` section.
pub(in crate::engine::tree_pull::two_phase) async fn commit_concurrent_window_locked(
    coord: &SyncCoordinator,
    mut latest_drive: DriveRecord,
    nodes: Vec<CloudNode>,
    params: ConcurrentWindowCommitParams<'_>,
) -> Result<TreeRebuildOutcome> {
    if params.changed_during_1b {
        let msg = format!(
            "网盘 '{}' 并发增量同步在窗口拉取期间持续推进游标 (Token={})，为防止目录树丢失窗口变更已中止本次覆盖，原有目录树与游标保持不变",
            latest_drive.drive_name, latest_drive.start_page_token
        );
        coord.emit_log("WARN", "TreeSync", &msg);
        bail!("{}", msg);
    }
    let (win_token, raw_window_changes) = match params.window_fetch_res {
        Ok(pair) => pair,
        Err(e) => {
            let msg = format!(
                "网盘 '{}' 并发增量同步已推进游标至 {}，但建树窗口变更补齐失败 ({})；为防止目录树丢失变更已中止本次覆盖，原有目录树与游标保持不变",
                latest_drive.drive_name, latest_drive.start_page_token, e
            );
            coord.emit_log("WARN", "TreeSync", &msg);
            bail!("{}", msg);
        }
    };

    let base_commit_token = latest_drive.start_page_token.clone();
    let safe_win_token =
        resolve_safe_window_token(win_token, params.token_before, &base_commit_token);

    let progress_msg = format!(
        "正在写入 SQLite ({} 节点) 与原子补齐窗口变更...",
        nodes.len()
    );
    latest_drive.start_page_token = base_commit_token.clone();
    replace_drive_tree_and_checkpoint(
        coord,
        params.job_id,
        progress_msg,
        latest_drive.clone(),
        nodes,
    )
    .await?;

    let mut outcome = commit_tree_pull_window_locked(
        coord,
        latest_drive,
        params.t0,
        base_commit_token,
        false,
        Ok((safe_win_token, raw_window_changes)),
    )
    .await?;
    outcome.needs_reconcile = true;
    outcome.has_unresolved_delete = true;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::resolve_safe_window_token;

    #[test]
    fn resolve_safe_window_token_falls_back_when_empty_or_unchanged() {
        assert_eq!(
            resolve_safe_window_token(String::new(), "tok_1", "tok_2"),
            "tok_2"
        );
        assert_eq!(
            resolve_safe_window_token("tok_1".to_string(), "tok_1", "tok_2"),
            "tok_2"
        );
        assert_eq!(
            resolve_safe_window_token("tok_3".to_string(), "tok_1", "tok_2"),
            "tok_3"
        );
    }
}
