use crate::models::{CloudStatusRule, PathRule, RegexMappingRule};
use anyhow::{bail, Result};
use parking_lot::Mutex;
use regex::Regex;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

use super::IntegrationDispatcher;

#[derive(Clone, Debug)]
pub(super) enum LocalProbeOutcome {
    Present,
    Missing,
    AccessDenied(String),
    Error(String),
}

pub(super) type LocalProbeResult = std::result::Result<LocalProbeOutcome, String>;
pub(super) type InFlightLocalProbes =
    Arc<Mutex<HashMap<String, watch::Receiver<Option<LocalProbeResult>>>>>;

struct InFlightLocalProbeGuard {
    map: InFlightLocalProbes,
    key: String,
    tx: Option<watch::Sender<Option<LocalProbeResult>>>,
}

impl InFlightLocalProbeGuard {
    fn finish(mut self, res: LocalProbeResult) {
        self.map.lock().remove(&self.key);
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(res));
        }
    }
}

impl Drop for InFlightLocalProbeGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            self.map.lock().remove(&self.key);
            let _ = tx.send(Some(Err("blocking probe task panicked".to_string())));
        }
    }
}

pub(super) fn apply_prefix_rules(input: &str, rules: &[PathRule]) -> String {
    let norm = input.replace('\\', "/");
    for r in rules {
        let from = r.from_prefix.trim().replace('\\', "/");
        if !from.is_empty() && norm.starts_with(&from) {
            let to = r.to_prefix.trim().replace('\\', "/");
            return format!("{}{}", to.trim_end_matches('/'), &norm[from.len()..]);
        }
    }
    norm
}

pub(super) fn apply_regex_rules(input: &str, rules: &[RegexMappingRule]) -> (String, bool) {
    let mut cur = input.replace('\\', "/");
    let mut matched = false;
    for r in rules {
        let pat = r.regex.trim();
        if pat.is_empty() {
            continue;
        }
        if let Ok(re) = Regex::new(pat) {
            if re.is_match(&cur) {
                cur = re.replace_all(&cur, r.replacement.as_str()).to_string();
                matched = true;
            }
        }
    }
    (cur, matched)
}

pub(super) fn apply_combined_mappings(
    input: &str,
    shared_regex: &[RegexMappingRule],
    own_regex: &[RegexMappingRule],
    prefix_rules: &[PathRule],
) -> (String, bool) {
    let (s1, m1) = apply_regex_rules(input, shared_regex);
    let (s2, m2) = apply_regex_rules(&s1, own_regex);
    let s3 = apply_prefix_rules(&s2, prefix_rules);
    let m3 = s3 != s2;
    (s3, m1 || m2 || m3)
}

pub(super) fn parent_dir_str(path_or_dir: &str) -> String {
    let norm = path_or_dir.replace('\\', "/");
    Path::new(&norm)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| "/".to_string())
}

pub(super) async fn probe_local_outcome_with_timeout<F>(
    dispatcher: &IntegrationDispatcher,
    dedup_key: &str,
    sign_file: &str,
    timeout: Duration,
    probe_fn: F,
) -> Result<String>
where
    F: FnOnce() -> LocalProbeOutcome + Send + 'static,
{
    let key = dedup_key.to_string();
    let mut rx = {
        let mut map = dispatcher.in_flight_local_probes.lock();
        if let Some(existing) = map.get(&key) {
            existing.clone()
        } else {
            let (tx, rx) = watch::channel(None);
            map.insert(key.clone(), rx.clone());
            let guard = InFlightLocalProbeGuard {
                map: Arc::clone(&dispatcher.in_flight_local_probes),
                key,
                tx: Some(tx),
            };
            tokio::task::spawn_blocking(move || {
                let outcome = probe_fn();
                guard.finish(Ok(outcome));
            });
            rx
        }
    };

    let result = match tokio::time::timeout(timeout, rx.wait_for(|v| v.is_some())).await {
        Ok(Ok(val)) => match val.as_ref() {
            Some(Ok(LocalProbeOutcome::Present)) => Ok(format!("本地标志文件正常 ({})", sign_file)),
            Some(Ok(LocalProbeOutcome::Missing)) => {
                bail!("本地标志文件不存在（疑似掉盘）: {}", sign_file)
            }
            Some(Ok(LocalProbeOutcome::AccessDenied(msg))) => bail!("{}", msg),
            Some(Ok(LocalProbeOutcome::Error(msg))) => bail!("{}", msg),
            Some(Err(e)) => bail!("本地标志文件检测任务异常 ({}): {}", sign_file, e),
            None => bail!("本地标志文件检测任务异常 ({}): 无返回结果", sign_file),
        },
        Ok(Err(e)) => bail!("本地标志文件检测任务异常 ({}): {}", sign_file, e),
        Err(_) => bail!(
            "本地标志文件检测超时（{}s，疑似挂载卡死）: {}",
            timeout.as_secs(),
            sign_file
        ),
    };
    result
}

#[cfg(test)]
pub(super) async fn probe_local_with_timeout<F>(
    dispatcher: &IntegrationDispatcher,
    sign_file: &str,
    timeout: Duration,
    probe_fn: F,
) -> Result<String>
where
    F: FnOnce() -> bool + Send + 'static,
{
    probe_local_outcome_with_timeout(dispatcher, sign_file, sign_file, timeout, move || {
        if probe_fn() {
            LocalProbeOutcome::Present
        } else {
            LocalProbeOutcome::Missing
        }
    })
    .await
}

pub(super) async fn check_mount_rule_with_timeout(
    dispatcher: &IntegrationDispatcher,
    rule: &CloudStatusRule,
    local_timeout: Duration,
) -> Result<String> {
    check_mount_rule_with_policy_and_timeout(dispatcher, rule, None, local_timeout).await
}

pub(super) async fn check_mount_rule_with_policy_and_timeout(
    dispatcher: &IntegrationDispatcher,
    rule: &CloudStatusRule,
    policy: Option<crate::filemanager::MountSignFilePolicy>,
    local_timeout: Duration,
) -> Result<String> {
    let mut checks = Vec::new();
    if !rule.sign_file.trim().is_empty() {
        let sign_file = rule.sign_file.trim();
        if let Some(ref p) = policy {
            crate::filemanager::validate_mount_sign_file_lexical(p, sign_file)?;
        }
        let sign_file_owned = sign_file.to_string();
        let policy_owned = policy.clone();
        let msg = probe_local_outcome_with_timeout(
            dispatcher,
            sign_file,
            sign_file,
            local_timeout,
            move || {
                let target_path = if let Some(ref p) = policy_owned {
                    match crate::filemanager::validate_mount_sign_file_with_policy(
                        p,
                        &sign_file_owned,
                    ) {
                        Ok(resolved) => resolved,
                        Err(e) => {
                            let msg = e.to_string();
                            if crate::filemanager::is_access_denied_error(&msg) {
                                return LocalProbeOutcome::AccessDenied(msg);
                            }
                            return LocalProbeOutcome::Error(msg);
                        }
                    }
                } else {
                    std::path::PathBuf::from(&sign_file_owned)
                };
                if target_path.exists() {
                    LocalProbeOutcome::Present
                } else {
                    LocalProbeOutcome::Missing
                }
            },
        )
        .await?;
        checks.push(msg);
    }
    if !rule.sign_file_url.trim().is_empty() {
        let sign_url = rule.sign_file_url.trim();
        dispatcher.validate_outbound_url(sign_url)?;
        let resp = dispatcher
            .lan_client
            .get(sign_url)
            .timeout(Duration::from_secs(12))
            .send()
            .await?;
        if !resp.status().is_success() && !resp.status().is_redirection() {
            bail!(
                "远程标志 URL 探活失败 HTTP {} ({})",
                resp.status(),
                rule.sign_file_url
            );
        }
        checks.push(format!("远程标志 URL 正常 (HTTP {})", resp.status()));
    }
    if checks.is_empty() {
        bail!("掉盘检测规则 '{}' 未填写标志文件路径或 URL", rule.name);
    }
    Ok(checks.join("；"))
}
