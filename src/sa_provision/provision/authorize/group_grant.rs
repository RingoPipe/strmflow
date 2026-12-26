use super::super::ProvisionJobCtx;
use crate::models::{DriveRecord, GoogleAccount, SaProvisionRunReport, SaProvisionStepLog};
use crate::sa_provision::helpers::sanitize_error_for_log;
use crate::sa_provision::SaProvisionService;
use anyhow::Result;

pub(super) struct GroupDriveGrantSpec<'a> {
    pub(super) group_email: &'a str,
    pub(super) norm_role: &'a str,
    pub(super) group_kind_label: &'a str,
    pub(super) progress_prefix: &'a str,
    pub(super) progress_verb: &'a str,
}

impl SaProvisionService {
    pub(super) async fn grant_group_to_drives(
        &self,
        admin_acc: &GoogleAccount,
        target_drives: &[DriveRecord],
        spec: GroupDriveGrantSpec<'_>,
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        let GroupDriveGrantSpec {
            group_email: ge,
            norm_role,
            group_kind_label,
            progress_prefix,
            progress_verb,
        } = spec;
        let mut granted_any = false;
        for (idx, drv) in target_drives.iter().enumerate() {
            if ctx.ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                break;
            }
            self.update_job_progress(
                ctx.job_id,
                format!(
                    "{} {} {}「{}」...",
                    progress_prefix, ge, progress_verb, drv.drive_name
                ),
                idx,
                Some(target_drives.len()),
            );
            match self
                .grant_or_update_drive_entity(
                    admin_acc,
                    crate::sa_provision::permissions::DriveEntityGrant {
                        drive_id: &drv.drive_id,
                        drive_name: &drv.drive_name,
                        perm_type: "group",
                        email: ge,
                        target_role: norm_role,
                    },
                    Some(ctx.ctrl),
                    report,
                )
                .await
            {
                Ok(()) => {
                    granted_any = true;
                    if report.cancelled {
                        break;
                    }
                }
                Err(e) => {
                    let msg = format!(
                        "授权{}到网盘「{}」失败: {}",
                        group_kind_label,
                        drv.drive_name,
                        sanitize_error_for_log(&e.to_string())
                    );
                    report.errors.push(msg.clone());
                    report.steps.push(SaProvisionStepLog {
                        stage: "drive_grant".into(),
                        ok: false,
                        message: msg,
                    });
                }
            }
        }
        Ok(granted_any)
    }
}
