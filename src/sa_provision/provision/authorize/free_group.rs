use super::super::ProvisionJobCtx;
use super::group_grant::GroupDriveGrantSpec;
use crate::models::{DriveRecord, SaProvisionRunReport, SaProvisionRunReq, SaProvisionStepLog};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};

impl SaProvisionService {
    pub(super) async fn provision_phase_b_free_group(
        &self,
        req: &SaProvisionRunReq,
        norm_role: &str,
        target_drives: &[DriveRecord],
        ctx: &ProvisionJobCtx<'_>,
        report: &mut SaProvisionRunReport,
    ) -> Result<bool> {
        let ge = req.group_email.trim();
        report.steps.push(SaProvisionStepLog {
            stage: "free_group_copy".into(),
            ok: true,
            message: format!(
                "已整理 {} 个 SA 邮箱（每批 10 个可一键复制粘贴至 Google 免费群组 {}）",
                report.target_sa_emails.len(),
                if ge.is_empty() {
                    "groups.google.com"
                } else {
                    ge
                }
            ),
        });

        let admin_id = req.drive_admin_account_id.trim();
        if admin_id.is_empty() {
            report.steps.push(SaProvisionStepLog {
                stage: "drive_grant_manual".into(),
                ok: true,
                message: format!(
                    "未填写共享盘管理员账号：已跳过自动加群到网盘，请稍后手动将群组 {} 添加到目标共享盘",
                    if ge.is_empty() { "（你的免费群组邮箱）" } else { ge }
                ),
            });
            return Ok(false);
        }
        if !req.grant_group_to_drives || ge.is_empty() || target_drives.is_empty() {
            return Ok(false);
        }

        let admin_acc = self
            .db
            .get_account(admin_id)
            .await?
            .ok_or_else(|| anyhow!("所选共享盘管理员账号不存在"))?;
        if admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }
        self.grant_group_to_drives(
            &admin_acc,
            target_drives,
            GroupDriveGrantSpec {
                group_email: ge,
                norm_role,
                group_kind_label: "免费群组",
                progress_prefix: "正在将免费群组",
                progress_verb: "加入网盘",
            },
            ctx,
            report,
        )
        .await
    }
}
