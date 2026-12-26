use super::partition::try_split_active_shard;
use super::query::{build_shard_page_query, build_shard_query_expr, collect_shard_page_nodes};
use super::types::{ShardExecCtx, ShardPullOutcome, TimeShard};
use crate::gdrive::tree::GdriveTreeClient;
use crate::gdrive::{AbortReason, ControlledJsonOutcome};
use crate::models::GoogleAccount;
use anyhow::Result;
use chrono::DateTime;
use std::sync::atomic::Ordering;

impl GdriveTreeClient<'_> {
    pub(in crate::gdrive::tree) async fn probe_drive_modified_time(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        ascending: bool,
        control: Option<&crate::job_control::JobControl>,
    ) -> Result<Option<i64>> {
        if let Some(ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return Ok(None);
            }
        }
        let mut q = vec![
            ("pageSize", "1".to_string()),
            ("q", "trashed = false".to_string()),
            (
                "orderBy",
                if ascending {
                    "modifiedTime asc".to_string()
                } else {
                    "modifiedTime desc".to_string()
                },
            ),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
            ("fields", "files(modifiedTime)".to_string()),
        ];
        if is_team_drive && drive_id != "root" {
            q.push(("corpora", "drive".to_string()));
            q.push(("driveId", drive_id.to_string()));
        } else {
            q.push(("corpora", "user".to_string()));
        }
        let files_url = self.hub.inner.drive_v3_url("/files");
        let abort_ctx = control.map(|c| crate::gdrive::RequestAbortCtx::from_control(Some(c)));
        let val = match self
            .hub
            .inner
            .get_json_with_retry_controlled(acc, &files_url, &q, abort_ctx)
            .await?
        {
            ControlledJsonOutcome::Value(v) => v,
            ControlledJsonOutcome::Aborted(_) => return Ok(None),
        };
        let ts = val
            .get("files")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|f| f.get("modifiedTime"))
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp());
        Ok(ts)
    }

    pub(in crate::gdrive) async fn pull_single_time_shard(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        shard: &TimeShard,
        exec_ctx: &ShardExecCtx<'_>,
    ) -> Result<ShardPullOutcome> {
        let want_ordered_split = exec_ctx.split_ctx.is_some();
        match self
            .pull_single_time_shard_pass(
                acc,
                drive_id,
                is_team_drive,
                shard,
                exec_ctx,
                want_ordered_split,
            )
            .await
        {
            Ok(res) => Ok(res),
            Err(e) if want_ordered_split && e.to_string().contains("incompleteSearch=true") => {
                // Retry this shard once without `orderBy` (and without mid-shard bisection) so
                // large shared drives where Google index degrades on sorted queries can still
                // complete losslessly. If unordered pull also returns incompleteSearch, fail hard.
                self.pull_single_time_shard_pass(
                    acc,
                    drive_id,
                    is_team_drive,
                    shard,
                    exec_ctx,
                    false,
                )
                .await
            }
            Err(e) => Err(e),
        }
    }

    async fn pull_single_time_shard_pass(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        shard: &TimeShard,
        exec_ctx: &ShardExecCtx<'_>,
        use_order_by_desc: bool,
    ) -> Result<ShardPullOutcome> {
        let q_expr = build_shard_query_expr(shard);
        let (mut out, mut page_token, mut pages_in_shard) = (Vec::new(), String::new(), 0usize);
        let (mut is_monotonic_desc, mut prev_mtime, mut min_seen_ts) =
            (use_order_by_desc, None, None);

        loop {
            if let Some(ctrl) = exec_ctx.abort_ctx.control {
                if ctrl.wait_if_paused_or_cancelled().await {
                    return Ok(ShardPullOutcome::Cancelled);
                }
            }
            if exec_ctx
                .abort_ctx
                .done_flag
                .is_some_and(|f| f.load(Ordering::SeqCst))
            {
                return Ok(ShardPullOutcome::PeerAborted);
            }
            let q = build_shard_page_query(
                &q_expr,
                drive_id,
                is_team_drive,
                use_order_by_desc,
                &page_token,
            );
            let files_url = self.hub.inner.drive_v3_url("/files");
            let val = match self
                .hub
                .inner
                .get_json_with_retry_controlled(acc, &files_url, &q, Some(exec_ctx.abort_ctx))
                .await?
            {
                ControlledJsonOutcome::Value(v) => v,
                ControlledJsonOutcome::Aborted(AbortReason::UserCancelled) => {
                    return Ok(ShardPullOutcome::Cancelled);
                }
                ControlledJsonOutcome::Aborted(AbortReason::PeerAborted) => {
                    return Ok(ShardPullOutcome::PeerAborted);
                }
            };
            pages_in_shard += 1;
            crate::gdrive::drive::check_incomplete_search(&val, "分片全量拉树", pages_in_shard)?;
            let added = collect_shard_page_nodes(
                &val,
                drive_id,
                &mut out,
                &mut is_monotonic_desc,
                &mut prev_mtime,
                &mut min_seen_ts,
            );
            let p_now = exec_ctx.pages_counter.fetch_add(1, Ordering::Relaxed) + 1;
            let n_now = exec_ctx.nodes_counter.fetch_add(added, Ordering::Relaxed) + added;
            (exec_ctx.on_progress)(p_now, n_now);

            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }
            // Dynamic work-stealing split: ONLY allowed when explicitly ordered by `modifiedTime desc`
            // and observed strictly descending across >= 3 pages, guaranteeing all unpulled items
            // strictly fall within `[start_ts, cursor_ts + 1)`.
            if use_order_by_desc && pages_in_shard >= 3 && is_monotonic_desc {
                if let Some(sub_shards) =
                    try_split_active_shard(shard, exec_ctx.split_ctx, min_seen_ts)
                {
                    return Ok(ShardPullOutcome::Completed(out, Some(sub_shards)));
                }
            }
            match self
                .hub
                .inner
                .sleep_list_delay(Some(exec_ctx.abort_ctx))
                .await
            {
                Some(AbortReason::UserCancelled) => return Ok(ShardPullOutcome::Cancelled),
                Some(AbortReason::PeerAborted) => return Ok(ShardPullOutcome::PeerAborted),
                None => {}
            }
        }
        Ok(ShardPullOutcome::Completed(out, None))
    }
}
