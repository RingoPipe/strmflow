use super::super::{CleanupJobCtx, CleanupRunOutput};
use super::report::{
    record_drive_revoke_dry_run, record_drive_revoke_failure, record_drive_revoke_success,
};
use super::DriveRevokeCtx;
use crate::models::{DrivePermissionBrief, DriveRecord};
use crate::sa_provision::helpers::gentle_throttle_sleep;
use crate::sa_provision::SaProvisionService;

struct DrivePermissionTarget<'a> {
    drv: &'a DriveRecord,
    perm: DrivePermissionBrief,
}

impl SaProvisionService {
    pub(super) async fn cleanup_revoke_single_drive(
        &self,
        drv: &DriveRecord,
        rev_ctx: &DriveRevokeCtx<'_>,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) {
        let Some(matched) = self
            .fetch_matched_drive_permissions(drv, rev_ctx, out)
            .await
        else {
            return;
        };
        for perm in matched {
            let target = DrivePermissionTarget { drv, perm };
            if !self
                .cleanup_revoke_single_permission(target, rev_ctx, ctx, out)
                .await
            {
                break;
            }
        }
    }

    async fn cleanup_revoke_single_permission(
        &self,
        target: DrivePermissionTarget<'_>,
        rev_ctx: &DriveRevokeCtx<'_>,
        ctx: &CleanupJobCtx<'_>,
        out: &mut CleanupRunOutput<'_>,
    ) -> bool {
        let DrivePermissionTarget { drv, perm } = target;
        if rev_ctx.dry_run {
            out.report.drive_matched += 1;
            record_drive_revoke_dry_run(drv, perm, out.report);
            return true;
        }
        if ctx.is_cancelled().await {
            out.report.cancelled = true;
            return false;
        }
        out.report.drive_matched += 1;
        match self
            .gdrive
            .admin()
            .delete_drive_permission(rev_ctx.admin_acc, &drv.drive_id, &perm.id)
            .await
        {
            Ok(()) => record_drive_revoke_success(drv, perm, out.report),
            Err(e) => record_drive_revoke_failure(drv, perm, rev_ctx, &e, out),
        }
        if gentle_throttle_sleep(450, 150, ctx.ctrl.map(std::sync::Arc::as_ref)).await {
            out.report.cancelled = true;
            return false;
        }
        true
    }
}
