use crate::models::CloudStatusRule;
use anyhow::{bail, Result};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

use crate::integrations::http::{
    drain_and_discard, send_measured_deferred, validate_target_url, CancelSignal,
    IntegrationOutcome, IntegrationTarget, MAX_DRAIN_BYTES,
};
use crate::integrations::IntegrationDispatcher;

#[derive(Clone, Debug)]
pub(in crate::integrations) enum LocalProbeOutcome {
    Present,
    Missing,
    AccessDenied(String),
    Error(String),
}

pub(in crate::integrations) type LocalProbeResult = std::result::Result<LocalProbeOutcome, String>;
pub(in crate::integrations) type InFlightLocalProbes =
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

pub(in crate::integrations) async fn probe_local_outcome_with_timeout<F>(
    dispatcher: &IntegrationDispatcher,
    dedup_key: &str,
    sign_file: &str,
    timeout: Duration,
    probe_fn: F,
) -> Result<String>
where
    F: FnOnce() -> LocalProbeOutcome + Send + 'static,
{
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    if cancel.is_cancelled() {
        bail!("本地标志文件检测已取消: {}", sign_file);
    }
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

    let wait_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("本地标志文件检测已取消: {}", sign_file),
        res = tokio::time::timeout(timeout, rx.wait_for(Option::is_some)) => res,
    };
    let result = match wait_res {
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
pub(in crate::integrations) async fn probe_local_with_timeout<F>(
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

pub(in crate::integrations) async fn check_mount_rule_with_timeout(
    dispatcher: &IntegrationDispatcher,
    rule: &CloudStatusRule,
    local_timeout: Duration,
) -> Result<String> {
    check_mount_rule_with_policy_and_timeout(dispatcher, rule, None, local_timeout).await
}

pub(in crate::integrations) async fn check_mount_rule_with_policy_and_timeout(
    dispatcher: &IntegrationDispatcher,
    rule: &CloudStatusRule,
    policy: Option<crate::path_confinement::MountSignFilePolicy>,
    local_timeout: Duration,
) -> Result<String> {
    let mut checks = Vec::new();
    if !rule.sign_file.trim().is_empty() {
        let sign_file = rule.sign_file.trim();
        if let Some(ref p) = policy {
            crate::path_confinement::validate_mount_sign_file_lexical(p, sign_file)?;
        }
        let sign_file_owned = sign_file.to_string();
        let policy_owned = policy;
        let msg = probe_local_outcome_with_timeout(
            dispatcher,
            sign_file,
            sign_file,
            local_timeout,
            move || {
                let target_path = if let Some(ref p) = policy_owned {
                    match crate::path_confinement::validate_mount_sign_file_with_policy(
                        p,
                        &sign_file_owned,
                    ) {
                        Ok(resolved) => resolved,
                        Err(e) => {
                            let msg = e.to_string();
                            if crate::path_confinement::is_access_denied_error(&msg) {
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
        validate_target_url(dispatcher, IntegrationTarget::MountProbe, sign_url).inspect_err(
            |e| {
                tracing::warn!(
                    rule = %rule.name,
                    error = %e,
                    "Remote mount probe blocked by outbound policy"
                );
            },
        )?;
        let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
        if cancel.is_cancelled() {
            bail!("远程标志 URL 探活已取消");
        }
        let req = dispatcher
            .lan_client
            .get(sign_url)
            .timeout(Duration::from_secs(12));
        let send_res = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("远程标志 URL 探活已取消"),
            res = send_measured_deferred(IntegrationTarget::MountProbe, req) => res,
        };
        let (resp, mut pending_metric) = send_res.map_err(|e| {
            let sanitized = e.without_url();
            tracing::warn!(
                rule = %rule.name,
                error = %sanitized,
                "Remote mount probe request failed"
            );
            sanitized
        })?;
        let status = resp.status();
        let cancelled_during_drain = tokio::select! {
            biased;
            _ = cancel.cancelled() => true,
            _ = drain_and_discard(resp, MAX_DRAIN_BYTES) => false,
        };
        if cancelled_during_drain {
            bail!("远程标志 URL 探活已取消");
        }
        if !status.is_success() && !status.is_redirection() {
            tracing::warn!(
                rule = %rule.name,
                status = status.as_u16(),
                "Remote mount probe returned unhealthy status"
            );
            bail!("远程标志 URL 探活失败 HTTP {}", status);
        }
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::Success);
        }
        checks.push(format!("远程标志 URL 正常 (HTTP {})", status));
    }
    if checks.is_empty() {
        bail!("掉盘检测规则 '{}' 未填写标志文件路径或 URL", rule.name);
    }
    Ok(checks.join("；"))
}
