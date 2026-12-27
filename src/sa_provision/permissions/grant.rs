use crate::job_control::JobControl;
use crate::models::{GoogleAccount, SaProvisionRunReport, SaProvisionStepLog};
use crate::sa_provision::helpers::{gentle_throttle_sleep, sanitize_error_for_log};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, Result};

pub(crate) struct DriveEntityGrant<'a> {
    pub(crate) drive_id: &'a str,
    pub(crate) drive_name: &'a str,
    pub(crate) perm_type: &'a str,
    pub(crate) email: &'a str,
    pub(crate) target_role: &'a str,
}

impl SaProvisionService {
    pub(crate) async fn grant_or_update_drive_entity(
        &self,
        admin_acc: &GoogleAccount,
        grant: DriveEntityGrant<'_>,
        control: Option<&JobControl>,
        report: &mut SaProvisionRunReport,
    ) -> Result<()> {
        let DriveEntityGrant {
            drive_id,
            drive_name,
            perm_type,
            email,
            target_role,
        } = grant;
        if let Some(ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                return Ok(());
            }
        }
        let perms = self
            .gdrive
            .admin()
            .list_drive_permissions(admin_acc, drive_id)
            .await
            .map_err(|e| anyhow!("{}", sanitize_error_for_log(&format!("{:#}", e))))?;
        let email_low = email.trim().to_lowercase();
        let existing = perms
            .iter()
            .find(|p| p.email_address.trim().to_lowercase() == email_low);

        let Some(existing) = existing else {
            if let Some(ctrl) = control {
                if ctrl.wait_if_paused_or_cancelled().await {
                    report.cancelled = true;
                    return Ok(());
                }
            }
            self.gdrive
                .admin()
                .create_drive_permission(admin_acc, drive_id, perm_type, email, target_role)
                .await
                .map_err(|e| anyhow!("{}", sanitize_error_for_log(&format!("{:#}", e))))?;
            report.drive_perms_created += 1;
            report.steps.push(SaProvisionStepLog {
                stage: "drive_grant".into(),
                ok: true,
                message: format!(
                    "网盘「{}」已授权 {} ({} / {})",
                    drive_name, email, perm_type, target_role
                ),
            });
            if gentle_throttle_sleep(1000, 300, control).await {
                report.cancelled = true;
            }
            return Ok(());
        };

        if existing.role.eq_ignore_ascii_case(target_role) {
            report.drive_perms_skipped += 1;
            report.steps.push(SaProvisionStepLog {
                stage: "drive_grant".into(),
                ok: true,
                message: format!(
                    "网盘「{}」已存在 {} ({})，跳过",
                    drive_name, email, existing.role
                ),
            });
            return Ok(());
        }

        if let Some(ctrl) = control {
            if ctrl.wait_if_paused_or_cancelled().await {
                report.cancelled = true;
                return Ok(());
            }
        }
        self.gdrive
            .admin()
            .update_drive_permission(admin_acc, drive_id, &existing.id, target_role)
            .await
            .map_err(|e| anyhow!("{}", sanitize_error_for_log(&format!("{:#}", e))))?;
        report.drive_perms_updated += 1;
        report.steps.push(SaProvisionStepLog {
            stage: "drive_grant".into(),
            ok: true,
            message: format!(
                "网盘「{}」已将 {} 角色从 {} 更新为 {}",
                drive_name, email, existing.role, target_role
            ),
        });
        if gentle_throttle_sleep(900, 250, control).await {
            report.cancelled = true;
        }
        Ok(())
    }
}
