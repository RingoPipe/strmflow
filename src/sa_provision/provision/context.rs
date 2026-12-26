use crate::job_control::JobControl;
use crate::models::{SaProvisionRunReport, SaProvisionRunReq};
use crate::sa_provision::SaProvisionService;
use anyhow::{bail, Result};
use std::time::Instant;

pub(super) struct ProvisionJobCtx<'a> {
    pub(super) job_id: &'a str,
    pub(super) ctrl: &'a JobControl,
}

pub(crate) fn resolve_provision_auth_mode(req: &SaProvisionRunReq) -> Result<String> {
    match req.auth_mode.trim().to_ascii_lowercase().as_str() {
        "generate_only" | "org_group" | "free_group" | "direct_sa" => {
            Ok(req.auth_mode.trim().to_ascii_lowercase())
        }
        "" => {
            if !req.drive_ids.is_empty() {
                Ok("direct_sa".to_string())
            } else {
                Ok("generate_only".to_string())
            }
        }
        other => bail!("不支持的授权模式: {}", other),
    }
}

pub(super) fn provision_action_label(auth_mode: &str) -> &'static str {
    match auth_mode {
        "org_group" => "SA 签发 + 域名群组全自动授权",
        "free_group" => "SA 签发 + 免费群组授权",
        "direct_sa" => "SA 签发 + 共享盘直加授权",
        _ => "GCP SA 自动批量签发",
    }
}

pub(super) fn init_provision_report(
    req: &SaProvisionRunReq,
    auth_mode: &str,
) -> SaProvisionRunReport {
    SaProvisionRunReport {
        project_id: req.project_id.trim().to_string(),
        pool_id: req.pool_id.trim().to_string(),
        auth_mode: auth_mode.to_string(),
        group_email: req.group_email.trim().to_string(),
        ..Default::default()
    }
}

impl SaProvisionService {
    pub(super) fn finalize_provision_report(&self, t0: Instant, report: &mut SaProvisionRunReport) {
        report.duration_ms = t0.elapsed().as_millis();
        self.emit_log(
            if report.errors.is_empty() {
                "SUCCESS"
            } else {
                "WARN"
            },
            "AutoSA",
            format!(
                "全自动 SA 任务结束 ({})：新签发 {} SA，群组 +{}，网盘授权 +{} / 更新 {} / 跳过 {}，错误 {} 条，耗时 {:.1}s",
                report.auth_mode,
                report.created_sa_count,
                report.group_members_added,
                report.drive_perms_created,
                report.drive_perms_updated,
                report.drive_perms_skipped,
                report.errors.len(),
                report.duration_ms as f64 / 1000.0
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{init_provision_report, provision_action_label, resolve_provision_auth_mode};
    use crate::models::SaProvisionRunReq;

    fn default_req() -> SaProvisionRunReq {
        serde_json::from_str("{}").expect("empty JSON deserializes to default SaProvisionRunReq")
    }

    #[test]
    fn test_resolve_provision_auth_mode_variants_defaults_and_invalid() {
        for (raw, expected) in [
            ("generate_only", "generate_only"),
            ("  ORG_GROUP ", "org_group"),
            ("Free_Group", "free_group"),
            ("direct_sa", "direct_sa"),
        ] {
            let mut req = default_req();
            req.auth_mode = raw.to_string();
            assert_eq!(resolve_provision_auth_mode(&req).unwrap(), expected);
        }

        let mut empty_without_drives = default_req();
        empty_without_drives.auth_mode = "   ".to_string();
        assert_eq!(
            resolve_provision_auth_mode(&empty_without_drives).unwrap(),
            "generate_only"
        );

        let mut empty_with_drives = default_req();
        empty_with_drives.auth_mode = String::new();
        empty_with_drives.drive_ids = vec!["drv-1".to_string()];
        assert_eq!(
            resolve_provision_auth_mode(&empty_with_drives).unwrap(),
            "direct_sa"
        );

        let mut invalid = default_req();
        invalid.auth_mode = "magic_mode".to_string();
        let err = resolve_provision_auth_mode(&invalid).unwrap_err();
        assert!(err.to_string().contains("不支持的授权模式"));
    }

    #[test]
    fn test_provision_action_label_and_init_report_trim_fields() {
        assert!(provision_action_label("org_group").contains("域名群组"));
        assert!(provision_action_label("free_group").contains("免费群组"));
        assert!(provision_action_label("direct_sa").contains("直加"));
        assert!(provision_action_label("generate_only").contains("批量签发"));
        assert_eq!(
            provision_action_label("unknown"),
            provision_action_label("generate_only")
        );

        let mut req = default_req();
        req.project_id = "  proj-1  ".to_string();
        req.pool_id = " pool-1 ".to_string();
        req.group_email = " team@example.com ".to_string();
        let report = init_provision_report(&req, "org_group");
        assert_eq!(report.project_id, "proj-1");
        assert_eq!(report.pool_id, "pool-1");
        assert_eq!(report.auth_mode, "org_group");
        assert_eq!(report.group_email, "team@example.com");
    }
}
