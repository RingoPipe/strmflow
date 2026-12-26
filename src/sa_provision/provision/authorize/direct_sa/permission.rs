use super::{DirectSaPermTarget, DriveDirectSaCounters};
use crate::models::{GoogleAccount, SaProvisionRunReport};
use crate::sa_provision::helpers::{gentle_throttle_sleep, sanitize_error_for_log};
use crate::sa_provision::SaProvisionService;

impl SaProvisionService {
    pub(super) async fn apply_direct_sa_permission(
        &self,
        admin_acc: &GoogleAccount,
        target: DirectSaPermTarget<'_>,
        control: Option<&crate::job_control::JobControl>,
        counters: &mut DriveDirectSaCounters,
        report: &mut SaProvisionRunReport,
    ) -> bool {
        let DirectSaPermTarget {
            drv,
            email,
            norm_role,
            existing,
        } = target;
        if let Some(ex) = existing {
            if ex.role.eq_ignore_ascii_case(norm_role) {
                counters.skipped += 1;
                report.drive_perms_skipped += 1;
                return false;
            }
            let ok = match self
                .gdrive
                .admin()
                .update_drive_permission(admin_acc, &drv.drive_id, &ex.id, norm_role)
                .await
            {
                Ok(()) => {
                    counters.updated += 1;
                    report.drive_perms_updated += 1;
                    true
                }
                Err(e) => {
                    report.errors.push(format!(
                        "更新 {} 在「{}」的角色失败: {}",
                        email,
                        drv.drive_name,
                        sanitize_error_for_log(&e.to_string())
                    ));
                    false
                }
            };
            if gentle_throttle_sleep(950, 250, control).await {
                report.cancelled = true;
            }
            return ok;
        }

        let ok = match self
            .gdrive
            .admin()
            .create_drive_permission(admin_acc, &drv.drive_id, "user", email, norm_role)
            .await
        {
            Ok(()) => {
                counters.created += 1;
                report.drive_perms_created += 1;
                true
            }
            Err(e) => {
                report.errors.push(format!(
                    "直加 {} 到「{}」失败: {}",
                    email,
                    drv.drive_name,
                    sanitize_error_for_log(&e.to_string())
                ));
                false
            }
        };
        if gentle_throttle_sleep(1050, 300, control).await {
            report.cancelled = true;
        }
        ok
    }
}
