#[cfg(not(test))]
use chrono::Utc;
use std::time::Duration;

use crate::job_control::JobControl;
use crate::models::{AccountPool, DrivePermissionBrief, DriveRecord, GoogleAccount, SaRevokeItem};
use crate::sa_provision::SaProvisionService;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;

pub(crate) use crate::drive_role::normalize_sa_drive_role as normalize_drive_perm_role;

pub(crate) fn select_drives_by_ids(
    drive_ids: &[String],
    all_drives: &[DriveRecord],
) -> Vec<DriveRecord> {
    let mut seen: HashSet<&str> = HashSet::with_capacity(drive_ids.len());
    drive_ids
        .iter()
        .filter_map(|did| {
            let trimmed = did.trim();
            if trimmed.is_empty() || !seen.insert(trimmed) {
                return None;
            }
            all_drives.iter().find(|d| d.drive_id == trimmed).cloned()
        })
        .collect()
}

/// Returns true if `email` is a non-empty, syntactically plausible group address and NOT a
/// consumer `@gmail.com` / `@googlemail.com` personal inbox.
pub(crate) fn is_valid_group_email_for_revoke(email: &str) -> bool {
    let trimmed = email.trim();
    if trimmed.is_empty()
        || trimmed.len() > 254
        || trimmed.chars().any(char::is_whitespace)
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_control() || matches!(b, b'/' | b'\\' | b'?' | b'#'))
    {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    let domain = domain.to_ascii_lowercase();
    let domain_labels_valid = !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
        && domain.split('.').all(|lbl| !lbl.is_empty());
    !local.is_empty()
        && !domain.is_empty()
        && domain.contains('.')
        && domain_labels_valid
        && !domain.contains('@')
        && domain != "gmail.com"
        && domain != "googlemail.com"
}

/// Validates a Cloud Identity / Google Workspace org group email (non-consumer, non-free-group).
pub(crate) fn validate_org_group_email(email: &str) -> Result<String> {
    let trimmed = email.trim();
    if trimmed.is_empty() {
        bail!("域名组织群组模式必须填写目标群组邮箱（例如 sa-pool@your-domain.com）");
    }
    if crate::gdrive::is_free_google_group_email(trimmed) {
        bail!(
            "域名组织群组模式不支持免费 @googlegroups.com 地址 '{}'，请改用「免费群组」模式",
            trimmed
        );
    }
    if !is_valid_group_email_for_revoke(trimmed) {
        bail!(
            "域名群组邮箱 '{}' 格式无效（请填写有效的组织域名群组邮箱，不可使用个人 Gmail）",
            trimmed
        );
    }
    Ok(trimmed.to_string())
}

/// Validates an existing GCP project ID input before passing it to GCP APIs.
pub(crate) fn validate_gcp_project_id_input(raw: &str) -> Result<String> {
    let pid = raw.trim();
    if pid.is_empty() {
        bail!("请选择已有 GCP 项目或勾选「新建 GCP 项目」");
    }
    if pid.len() > 63
        || !pid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        bail!("无效的 GCP 项目 ID（仅允许字母、数字、连字符或下划线，且不超过 63 个字符）");
    }
    Ok(pid.to_string())
}

/// Validates an explicitly supplied project ID for creating a new GCP project (`6..=30` chars).
pub(crate) fn validate_new_gcp_project_id(raw: &str) -> Result<String> {
    let pid = raw.trim().to_ascii_lowercase();
    let valid_chars = pid
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let starts_lower = pid.bytes().next().is_some_and(|b| b.is_ascii_lowercase());
    let ends_dash = pid.ends_with('-');
    if pid.len() < 6 || pid.len() > 30 || !valid_chars || !starts_lower || ends_dash {
        bail!(
            "新建 GCP 项目 ID 无效（需为 6~30 位小写字母/数字/连字符，以小写字母开头且不能以连字符结尾）"
        );
    }
    Ok(pid)
}

/// Validates an SA name prefix before planning service account IDs.
pub(crate) fn validate_sa_name_prefix(raw: &str) -> Result<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok("sf-sa");
    }
    if trimmed.len() > 64 || trimmed.bytes().any(|b| b.is_ascii_control()) {
        bail!("SA 名称前缀无效（长度不能超过 64 个字符且不能包含控制字符）");
    }
    Ok(trimmed)
}

/// Returns true when an upstream error indicates the target cloud resource is already absent (HTTP 404).
pub(crate) fn is_not_found_error(err_msg: &str) -> bool {
    let low = err_msg.to_ascii_lowercase();
    low.contains("http 404")
        || low.contains("404 not found")
        || low.contains("\"code\": 404")
        || low.contains("\"code\":404")
        || low.contains("\"status\": \"not_found\"")
        || low.contains("\"status\":\"not_found\"")
        || low.contains("resource not found")
}

/// Redacts private keys, bearer/basic tokens, JWTs, and OAuth/IAM secret fields from error strings
/// before they are recorded into reports or emitted to logs.
pub(crate) fn sanitize_error_for_log(raw: &str) -> String {
    use regex::Regex;
    use std::sync::OnceLock;

    static PEM_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static AUTH_HEADER_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static ESCAPED_JSON_SECRET_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static JSON_SECRET_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static KV_SECRET_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static GOOGLE_TOKEN_RE: OnceLock<Option<Regex>> = OnceLock::new();
    static JWT_RE: OnceLock<Option<Regex>> = OnceLock::new();

    let mut out = raw.to_string();

    if let Some(re) = PEM_RE.get_or_init(|| {
        Regex::new(r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)").ok()
    }) {
        out = re
            .replace_all(&out, "[REDACTED_PRIVATE_KEY]")
            .into_owned();
    }

    if let Some(re) = AUTH_HEADER_RE
        .get_or_init(|| Regex::new(r#"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{8,}"#).ok())
    {
        out = re.replace_all(&out, "$1 [REDACTED]").into_owned();
    }

    if let Some(re) = ESCAPED_JSON_SECRET_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(\\"(?:private_key|privateKeyData|access_token|refresh_token|client_secret|id_token|api_key|authorization|assertion|client_assertion)\\"\s*:\s*\\")(?:[^"\\]|\\[^"])*(\\"|$)"#,
        )
        .ok()
    }) {
        out = re.replace_all(&out, "${1}[REDACTED]${2}").into_owned();
    }

    if let Some(re) = JSON_SECRET_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)("(?:private_key|privateKeyData|access_token|refresh_token|client_secret|id_token|api_key|authorization|assertion|client_assertion)"\s*:\s*")(?:[^"\\]|\\.)*("|$)"#,
        )
        .ok()
    }) {
        out = re.replace_all(&out, "${1}[REDACTED]${2}").into_owned();
    }

    if let Some(re) = KV_SECRET_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)((?:\b(?:access_token|refresh_token|client_secret|id_token|private_key|api_key|assertion|client_assertion|password|secret|token)|[?&]key)=)[^&\s"',;}]+"#,
        )
        .ok()
    }) {
        out = re.replace_all(&out, "${1}[REDACTED]").into_owned();
    }

    if let Some(re) = GOOGLE_TOKEN_RE.get_or_init(|| {
        Regex::new(r#"(?:ya29\.[A-Za-z0-9._~+/-]{10,}|1//[A-Za-z0-9._~+/-]{10,})"#).ok()
    }) {
        out = re.replace_all(&out, "[REDACTED_TOKEN]").into_owned();
    }

    if let Some(re) = JWT_RE.get_or_init(|| {
        Regex::new(r#"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b"#).ok()
    }) {
        out = re.replace_all(&out, "[REDACTED_JWT]").into_owned();
    }

    out
}

pub(crate) fn build_revoke_item(
    drv: &DriveRecord,
    perm: DrivePermissionBrief,
    revoked: bool,
    error: String,
) -> SaRevokeItem {
    SaRevokeItem {
        drive_id: drv.drive_id.clone(),
        drive_name: drv.drive_name.clone(),
        permission_id: perm.id,
        perm_type: perm.perm_type,
        email: perm.email_address,
        role: perm.role,
        revoked,
        error,
    }
}

/// Filters Drive permissions for revocation with strict type boundaries:
/// - `user` permissions match ONLY verified Service Account emails (`sa_emails_lower`)
/// - `group` permissions match ONLY the explicit valid group email (`group_email_lower`)
/// - all other permission types (`domain`, `anyone`, etc.) are never matched
pub(crate) fn filter_safe_drive_revoke_permissions(
    perms: &[DrivePermissionBrief],
    sa_emails_lower: &HashSet<String>,
    group_email_lower: Option<&str>,
) -> Vec<DrivePermissionBrief> {
    let valid_group = group_email_lower
        .map(str::trim)
        .filter(|g| is_valid_group_email_for_revoke(g))
        .map(str::to_lowercase);

    let mut combined = sa_emails_lower.clone();
    if let Some(ref g) = valid_group {
        combined.insert(g.clone());
    }
    if combined.is_empty() {
        return Vec::new();
    }

    crate::gdrive::match_permissions_for_revoke(perms, &combined)
        .into_iter()
        .filter(|p| {
            let em = p.email_address.trim().to_lowercase();
            if p.perm_type.eq_ignore_ascii_case("group") {
                valid_group.as_deref().is_some_and(|g| g == em)
            } else if p.perm_type.eq_ignore_ascii_case("user") {
                sa_emails_lower.contains(&em)
            } else {
                false
            }
        })
        .collect()
}

impl SaProvisionService {
    pub(crate) async fn resolve_drive_admin_account(
        &self,
        account_id: &str,
        allow_read_only: bool,
        missing_err: &str,
    ) -> Result<GoogleAccount> {
        let admin_acc = self
            .db
            .get_account(account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("{}", missing_err))?;
        if !allow_read_only && admin_acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            );
        }
        Ok(admin_acc)
    }

    pub(crate) async fn resolve_oauth_admin_account(
        &self,
        account_id: &str,
        allow_read_only: bool,
        missing_err: &str,
        sa_err: &str,
    ) -> Result<GoogleAccount> {
        let acc = self
            .db
            .get_account(account_id.trim())
            .await?
            .ok_or_else(|| anyhow!("{}", missing_err))?;
        if acc.is_service_account() {
            bail!("{}", sa_err);
        }
        if !allow_read_only && acc.read_only_lock {
            bail!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                acc.name
            );
        }
        Ok(acc)
    }

    pub(crate) async fn resolve_pool_and_sa_targets(
        &self,
        pool_id: &str,
        account_ids: &[String],
    ) -> Result<(Option<AccountPool>, Vec<GoogleAccount>, HashSet<String>)> {
        let pool_id = pool_id.trim().to_string();
        let initial_acc_ids = account_ids.to_vec();
        self.db
            .run_blocking(move |db| {
                let pool_opt = if !pool_id.is_empty() {
                    db.get_pool(&pool_id)?
                } else {
                    None
                };
                let mut acc_ids: Vec<String> = Vec::new();
                let mut seen_ids: HashSet<String> = HashSet::new();
                for aid in &initial_acc_ids {
                    let trimmed = aid.trim();
                    if !trimmed.is_empty() && seen_ids.insert(trimmed.to_string()) {
                        acc_ids.push(trimmed.to_string());
                    }
                }
                if let Some(ref pool) = pool_opt {
                    for aid in &pool.account_ids {
                        let trimmed = aid.trim();
                        if !trimmed.is_empty() && seen_ids.insert(trimmed.to_string()) {
                            acc_ids.push(trimmed.to_string());
                        }
                    }
                }
                let mut target_sa_accounts: Vec<GoogleAccount> = Vec::new();
                let mut target_sa_emails_lower: HashSet<String> = HashSet::new();
                let mut seen_account_ids: HashSet<String> = HashSet::new();
                for aid in &acc_ids {
                    let Some(acc) = db.get_account(aid)? else {
                        continue;
                    };
                    // Safety guard: strictly match Service Accounts from pools/ids, never personal Gmail owners
                    if acc.is_service_account()
                        && !acc.email.trim().is_empty()
                        && seen_account_ids.insert(acc.id.clone())
                    {
                        target_sa_emails_lower.insert(acc.email.trim().to_lowercase());
                        target_sa_accounts.push(acc);
                    }
                }
                Ok((pool_opt, target_sa_accounts, target_sa_emails_lower))
            })
            .await
    }

    pub(crate) async fn list_matched_drive_permissions(
        &self,
        admin_acc: &GoogleAccount,
        drv: &DriveRecord,
        sa_emails_lower: &HashSet<String>,
        group_email_lower: Option<&str>,
    ) -> Result<Vec<DrivePermissionBrief>> {
        let perms = self
            .gdrive
            .admin()
            .list_drive_permissions(admin_acc, &drv.drive_id)
            .await?;
        Ok(filter_safe_drive_revoke_permissions(
            &perms,
            sa_emails_lower,
            group_email_lower,
        ))
    }
}

pub(crate) async fn gentle_throttle_sleep_duration(
    dur: Duration,
    ctrl: Option<&JobControl>,
) -> bool {
    if let Some(ctrl) = ctrl {
        if ctrl.is_cancelled() {
            return true;
        }
        tokio::select! {
            biased;
            _ = ctrl.cancelled() => true,
            _ = tokio::time::sleep(dur) => ctrl.is_cancelled(),
        }
    } else {
        tokio::time::sleep(dur).await;
        false
    }
}

#[cfg(test)]
pub(crate) async fn gentle_throttle_sleep(
    _base_ms: u64,
    _jitter_ms: u64,
    ctrl: Option<&JobControl>,
) -> bool {
    if ctrl.is_some_and(JobControl::is_cancelled) {
        return true;
    }
    tokio::task::yield_now().await;
    ctrl.is_some_and(JobControl::is_cancelled)
}

#[cfg(not(test))]
pub(crate) async fn gentle_throttle_sleep(
    base_ms: u64,
    jitter_ms: u64,
    ctrl: Option<&JobControl>,
) -> bool {
    let jitter = if jitter_ms > 0 {
        (Utc::now().timestamp_subsec_nanos() as u64) % jitter_ms
    } else {
        0
    };
    gentle_throttle_sleep_duration(Duration::from_millis(base_ms.saturating_add(jitter)), ctrl)
        .await
}

/// Determines whether a `create_service_account_key` error is transient (such as Google IAM
/// eventual-consistency 404 propagation delay, 429 rate-limit, 5xx, or network timeout) and
/// therefore worth retrying with exponential backoff.
pub(crate) fn is_retryable_sa_key_error(err_msg: &str) -> bool {
    let low = err_msg.to_ascii_lowercase();
    // Never retry hard configuration, org-policy, scope, or permission failures
    if low.contains("尚未启用")
        || low.contains("缺少 gcp")
        || low.contains("只读保护")
        || low.contains("service_disabled")
        || low.contains("accessnotconfigured")
        || low.contains("permission_denied")
        || low.contains("key_creation_disabled")
        || low.contains("disableserviceaccountkeycreation")
        || low.contains("maximum number of keys")
        || low.contains("invalid_argument")
        || low.contains("failed_precondition")
        || low.contains("http 403")
        || low.contains("403 forbidden")
        || low.contains("\"code\": 403")
        || low.contains("\"code\":403")
        || low.contains("http 400")
        || low.contains("400 bad request")
        || low.contains("\"code\": 400")
        || low.contains("\"code\":400")
    {
        return false;
    }

    low.contains("http 404")
        || low.contains("404 not found")
        || low.contains("\"code\": 404")
        || low.contains("\"code\":404")
        || low.contains("not_found")
        || low.contains("not found")
        || low.contains("does not exist")
        || low.contains("unknown service account")
        || low.contains("http 409")
        || low.contains("aborted")
        || low.contains("concurrent")
        || low.contains("http 429")
        || low.contains("too many requests")
        || low.contains("rate_limit")
        || low.contains("ratelimitexceeded")
        || low.contains("resource_exhausted")
        || low.contains("http 500")
        || low.contains("http 502")
        || low.contains("http 503")
        || low.contains("http 504")
        || low.contains("unavailable")
        || low.contains("internal")
        || low.contains("deadline_exceeded")
        || low.contains("timeout")
        || low.contains("timed out")
        || low.contains("max retries exceeded")
        || low.contains("超过最大重试次数")
        || low.contains("connection")
        || low.contains("reset")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    #[tokio::test]
    async fn test_gentle_throttle_sleep_duration_exits_promptly_on_cancel() {
        let ctrl = Arc::new(JobControl::new());
        let ctrl_cancel = Arc::clone(&ctrl);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            ctrl_cancel.cancel();
        });

        let started = Instant::now();
        let cancelled =
            gentle_throttle_sleep_duration(Duration::from_secs(30), Some(ctrl.as_ref())).await;
        assert!(cancelled, "sleep must report cancellation");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "cancelled throttle sleep must exit promptly (elapsed {:?})",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn test_gentle_throttle_sleep_duration_and_test_helper_paths() {
        assert!(!gentle_throttle_sleep_duration(Duration::from_millis(1), None).await);

        let ctrl = JobControl::new();
        assert!(!gentle_throttle_sleep_duration(Duration::from_millis(1), Some(&ctrl)).await);
        assert!(!gentle_throttle_sleep(1000, 500, None).await);
        assert!(!gentle_throttle_sleep(1000, 500, Some(&ctrl)).await);

        ctrl.cancel();
        assert!(gentle_throttle_sleep_duration(Duration::from_secs(30), Some(&ctrl)).await);
        assert!(gentle_throttle_sleep(1000, 500, Some(&ctrl)).await);
    }

    #[test]
    fn test_is_retryable_sa_key_error_precedence_and_unknown_errors() {
        assert!(!is_retryable_sa_key_error(""));
        assert!(!is_retryable_sa_key_error("unexpected serialization error"));
        assert!(!is_retryable_sa_key_error(
            "HTTP 403 Forbidden: connection timed out while checking permission"
        ));
        assert!(!is_retryable_sa_key_error(
            "FAILED_PRECONDITION: 404 not found"
        ));
        assert!(!is_retryable_sa_key_error("缺少 GCP IAM 权限导致 HTTP 500"));
        assert!(is_retryable_sa_key_error("HTTP 504 DEADLINE_EXCEEDED"));
        assert!(is_retryable_sa_key_error(
            "请求超过最大重试次数，请稍后再试"
        ));
        assert!(is_retryable_sa_key_error("{\"code\": 404}"));
    }

    fn sample_helper_drive(id: &str, name: &str) -> DriveRecord {
        DriveRecord {
            drive_id: id.into(),
            account_id: "admin".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: name.into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: crate::models::CloudProviderType::GoogleDrive,
            provider_config_json: "{}".to_string(),
        }
    }

    #[test]
    fn test_select_drives_by_ids_and_build_revoke_item() {
        let all = vec![
            sample_helper_drive("drv-1", "Movies"),
            sample_helper_drive("drv-2", "Shows"),
        ];
        assert!(select_drives_by_ids(&[], &all).is_empty());
        let selected =
            select_drives_by_ids(&[" drv-2 ".into(), "unknown".into(), "drv-1".into()], &all);
        let ids: Vec<&str> = selected.iter().map(|d| d.drive_id.as_str()).collect();
        assert_eq!(ids, vec!["drv-2", "drv-1"]);

        let item = build_revoke_item(
            &all[0],
            DrivePermissionBrief {
                id: "perm-1".into(),
                perm_type: "user".into(),
                role: "reader".into(),
                email_address: "sa-1@demo.iam.gserviceaccount.com".into(),
                display_name: "SA 1".into(),
            },
            false,
            "403 forbidden".into(),
        );
        assert_eq!(item.drive_id, "drv-1");
        assert_eq!(item.drive_name, "Movies");
        assert_eq!(item.permission_id, "perm-1");
        assert_eq!(item.email, "sa-1@demo.iam.gserviceaccount.com");
        assert!(!item.revoked);
        assert_eq!(item.error, "403 forbidden");
    }

    #[tokio::test]
    async fn test_resolve_drive_admin_account_and_pool_sa_targets() {
        use crate::db::Database;
        use crate::gdrive::GoogleDriveHub;
        use crate::models::{GoogleAuthType, PoolScheduleStrategy};
        use crate::sa_provision::{SaProvisionJobGuard, SaProvisionRuntime};
        use chrono::Utc;
        use std::sync::Arc;
        use uuid::Uuid;

        struct NoopRuntime;
        impl SaProvisionRuntime for NoopRuntime {
            fn begin_job(
                &self,
                _kind: &str,
                _target_id: &str,
                _target_name: &str,
                _action_label: &str,
                _phase: &str,
            ) -> SaProvisionJobGuard {
                SaProvisionJobGuard::new("noop", Arc::new(JobControl::new()), None)
            }
            fn has_active_job(&self, _kind: &str, _target_id: &str) -> bool {
                false
            }
            fn update_job_progress(
                &self,
                _job_id: &str,
                _phase: String,
                _processed: usize,
                _total: Option<usize>,
            ) {
            }
            fn emit_log(&self, _level: &str, _scope: &str, _message: String) {}
        }

        let tmp_dir =
            std::env::temp_dir().join(format!("strmflow_helpers_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let bdb = db.blocking();
        let svc = SaProvisionService::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            Arc::new(NoopRuntime),
        );

        let make_acc = |id: &str, email: &str, is_sa: bool, ro: bool| GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: email.into(),
            auth_type: if is_sa {
                GoogleAuthType::ServiceAccount
            } else {
                GoogleAuthType::OAuth
            },
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: "proj".into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: ro,
            created_at: Utc::now(),
        };

        bdb.upsert_account(&make_acc("ro_admin", "ro@example.com", false, true))
            .unwrap();
        bdb.upsert_account(&make_acc("rw_admin", "rw@example.com", false, false))
            .unwrap();
        bdb.upsert_account(&make_acc(
            "sa_1",
            " SA-1@Demo.iam.gserviceaccount.com ",
            true,
            true,
        ))
        .unwrap();
        bdb.upsert_account(&make_acc("sa_blank", "   ", true, true))
            .unwrap();
        bdb.upsert_pool(&AccountPool {
            id: "pool_h".into(),
            name: "PoolH".into(),
            description: String::new(),
            account_ids: vec!["sa_1".into(), "rw_admin".into(), "sa_blank".into()],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 0,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        })
        .unwrap();

        let missing = svc
            .resolve_drive_admin_account("missing", false, "missing_admin_marker")
            .await
            .unwrap_err();
        assert!(missing.to_string().contains("missing_admin_marker"));

        let ro_err = svc
            .resolve_drive_admin_account(" ro_admin ", false, "missing")
            .await
            .unwrap_err();
        assert!(ro_err.to_string().contains("只读保护"));

        let ro_ok = svc
            .resolve_drive_admin_account(" ro_admin ", true, "missing")
            .await
            .unwrap();
        assert_eq!(ro_ok.id, "ro_admin");

        let (pool_opt, sas, emails) = svc
            .resolve_pool_and_sa_targets(
                " pool_h ",
                &["sa_1".into(), "missing_sa".into(), "rw_admin".into()],
            )
            .await
            .unwrap();
        assert_eq!(pool_opt.unwrap().id, "pool_h");
        assert_eq!(sas.len(), 1);
        assert_eq!(sas[0].id, "sa_1");
        assert_eq!(emails.len(), 1);
        assert!(emails.contains("sa-1@demo.iam.gserviceaccount.com"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
