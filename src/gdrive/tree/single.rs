use super::GdriveTreeClient;
use crate::gdrive::tree::PooledPullResult;
use crate::gdrive::{ControlledJsonOutcome, RequestAbortCtx};
use crate::models::{CloudNode, GoogleAccount};
use anyhow::{bail, Result};

impl GdriveTreeClient<'_> {
    /// Returns `Ok(None)` when cancelled by user (caller leaves existing SQLite tree untouched).
    pub async fn pull_full_drive_tree_controlled<F>(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        control: Option<&crate::job_control::JobControl>,
        mut on_progress: F,
    ) -> Result<Option<(String, Vec<CloudNode>)>>
    where
        F: FnMut(usize, usize),
    {
        if let Some(ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return Ok(None);
            }
        }
        let start_token = self
            .hub
            .inner
            .drive()
            .get_start_page_token(acc, drive_id, is_team_drive)
            .await?;
        let mut nodes = Vec::new();
        let mut page_token = String::new();
        let mut page_num = 0usize;

        loop {
            if let Some(ctrl) = control {
                if ctrl.wait_if_paused_or_cancelled().await {
                    return Ok(None);
                }
            }
            let mut q = vec![
                ("pageSize", "1000".to_string()),
                ("q", "trashed = false".to_string()),
                ("supportsAllDrives", "true".to_string()),
                ("includeItemsFromAllDrives", "true".to_string()),
                (
                    "fields",
                    "incompleteSearch,nextPageToken,files(id,name,parents,mimeType,size,md5Checksum,modifiedTime,shortcutDetails(targetId,targetMimeType))"
                        .to_string(),
                ),
            ];
            if is_team_drive && drive_id != "root" {
                q.push(("corpora", "drive".to_string()));
                q.push(("driveId", drive_id.to_string()));
            } else {
                q.push(("corpora", "user".to_string()));
            }
            if !page_token.is_empty() {
                q.push(("pageToken", page_token.clone()));
            }

            let files_url = self.hub.inner.drive_v3_url("/files");
            let val = match self
                .hub
                .inner
                .get_json_with_retry_controlled(
                    acc,
                    &files_url,
                    &q,
                    Some(RequestAbortCtx::from_control(control)),
                )
                .await
            {
                Ok(ControlledJsonOutcome::Value(v)) => v,
                Ok(ControlledJsonOutcome::Aborted(_)) => return Ok(None),
                Err(e) => {
                    let es = e.to_string();
                    if page_num > 0
                        && (es.contains("HTTP 400")
                            || es.contains("pageToken")
                            || es.contains("Invalid Value"))
                    {
                        bail!("分页游标已过期（暂停时间过长），请重新点击全量拉取: {}", es);
                    }
                    return Err(e);
                }
            };
            page_num += 1;
            crate::gdrive::drive::check_incomplete_search(&val, "单流全量拉树", page_num)?;
            if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
                for f in files {
                    if let Some(node) = crate::gdrive::drive::parse_file_json(f, drive_id) {
                        nodes.push(node);
                    }
                }
            }
            on_progress(page_num, nodes.len());
            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if page_token.is_empty() {
                break;
            }
            if self
                .hub
                .inner
                .sleep_list_delay(Some(RequestAbortCtx::from_control(control)))
                .await
                .is_some()
            {
                return Ok(None);
            }
        }
        if control.map(|c| c.is_cancelled()).unwrap_or(false) {
            return Ok(None);
        }
        Ok(Some((start_token, nodes)))
    }

    pub(super) async fn pull_single_stream_fallback<F>(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        control: Option<&crate::job_control::JobControl>,
        calibrate: bool,
        on_progress: F,
    ) -> Result<Option<PooledPullResult>>
    where
        F: Fn(usize, usize, usize, bool) + Send + Sync + 'static,
    {
        let res = self
            .pull_full_drive_tree_controlled(acc, drive_id, is_team_drive, control, |p, n| {
                on_progress(p, n, 1, false);
            })
            .await?;
        Ok(res.map(|(tok, nodes)| PooledPullResult {
            start_token: tok,
            nodes,
            used_workers: 1,
            calibrated_workers: if calibrate { Some(1) } else { None },
            calibration_finalized: true,
        }))
    }
}
