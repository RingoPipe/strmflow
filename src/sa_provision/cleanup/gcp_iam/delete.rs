use super::super::{CleanupJobCtx, CleanupRunOutput};
use crate::models::{GcpSaCleanupItem, GoogleAccount};
use crate::sa_provision::helpers::{gentle_throttle_sleep, sanitize_error_for_log};
use crate::sa_provision::SaProvisionService;

pub(super) struct GcpSaDeleteTarget<'a> {
    pub(super) pid: &'a str,
    pub(super) email: String,
    pub(super) exists: bool,
    pub(super) dry_run: bool,
}

pub(super) struct GcpSaDeleteProgress {
    pub(super) total: usize,
    pub(super) done: usize,
}

impl SaProvisionService {
    pub(super) fn record_unlisted_project_sas(
        pid: &str,
        emails: Vec<String>,
        error_msg: String,
        out: &mut CleanupRunOutput<'_>,
    ) {
        for em in emails {
            out.failure_tracker.block_email(&em);
            out.report.gcp_sas.push(GcpSaCleanupItem {
                project_id: pid.to_string(),
                sa_email: em,
                exists_in_gcp: true,
                deleted: false,
                error: error_msg.clone(),
            });
        }
    }

    pub(super) async fn cleanup_delete_single_gcp_sa(
        &self,
        gcp_acc: &GoogleAccount,
        target: GcpSaDeleteTarget<'_>,
        progress: &mut GcpSaDeleteProgress,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) -> bool {
        let GcpSaDeleteTarget {
            pid,
            email: em,
            exists,
            dry_run,
        } = target;
        if dry_run || !exists {
            if exists {
                out.report.gcp_sas_matched += 1;
            }
            out.report.gcp_sas.push(GcpSaCleanupItem {
                project_id: pid.to_string(),
                sa_email: em,
                exists_in_gcp: exists,
                deleted: false,
                error: if exists {
                    String::new()
                } else {
                    "云端已不存在（跳过）".into()
                },
            });
            return true;
        }

        if ctx.is_cancelled().await {
            out.report.cancelled = true;
            return false;
        }
        out.report.gcp_sas_matched += 1;
        progress.done += 1;
        ctx.update_progress(
            self,
            format!(
                "阶段 3 · 删除 GCP 云端 SA ({}/{})：{}",
                progress.done, progress.total, em
            ),
            progress.done,
            Some(progress.total),
        );
        match self
            .gdrive
            .admin()
            .delete_service_account(gcp_acc, pid, &em)
            .await
        {
            Ok(()) => {
                out.report.gcp_sas_deleted += 1;
                out.report.gcp_sas.push(GcpSaCleanupItem {
                    project_id: pid.to_string(),
                    sa_email: em,
                    exists_in_gcp: true,
                    deleted: true,
                    error: String::new(),
                });
            }
            Err(e) => {
                out.failure_tracker.block_email(&em);
                let emsg = sanitize_error_for_log(&e.to_string());
                out.report
                    .errors
                    .push(format!("删除 GCP SA {} 失败: {}", em, emsg));
                out.report.gcp_sas.push(GcpSaCleanupItem {
                    project_id: pid.to_string(),
                    sa_email: em,
                    exists_in_gcp: true,
                    deleted: false,
                    error: emsg,
                });
            }
        }
        if gentle_throttle_sleep(450, 150, ctx.ctrl.map(std::sync::Arc::as_ref)).await {
            out.report.cancelled = true;
            return false;
        }
        true
    }
}
