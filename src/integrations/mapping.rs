use crate::models::{CloudStatusRule, EmbyServerConfig, PathRule, RegexMappingRule};
use anyhow::{bail, Result};
use parking_lot::Mutex;
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

use super::http::{
    send_measured_deferred, validate_target_url, IntegrationOutcome, IntegrationTarget,
};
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

pub(super) struct CompiledRegexRule {
    regex: Regex,
    replacement: String,
}

pub(super) struct CompiledPrefixRule {
    from_prefix: String,
    to_prefix: String,
}

pub(super) struct CompiledPathMappings {
    regex_rules: Vec<CompiledRegexRule>,
    prefix_rules: Vec<CompiledPrefixRule>,
}

pub(super) fn compile_regex_rules(rules: &[RegexMappingRule]) -> Vec<CompiledRegexRule> {
    let mut compiled = Vec::with_capacity(rules.len());
    for r in rules {
        let pat = r.regex.trim();
        if pat.is_empty() {
            continue;
        }
        if let Ok(regex) = Regex::new(pat) {
            compiled.push(CompiledRegexRule {
                regex,
                replacement: r.replacement.clone(),
            });
        }
    }
    compiled
}

/// Normalizes a prefix rule path to forward slashes and strips trailing slashes
/// while preserving POSIX root `/` and Windows drive roots such as `C:/`.
fn normalize_prefix(raw: &str) -> String {
    let norm = raw.trim().replace('\\', "/");
    if norm.is_empty() {
        return String::new();
    }
    let trimmed = norm.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_string();
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && norm.ends_with('/')
    {
        return format!("{}/", trimmed);
    }
    trimmed.to_string()
}

fn join_prefix_and_rel(to: &str, rel: &str) -> String {
    let rel_clean = rel.trim_start_matches('/');
    if rel_clean.is_empty() {
        if to.is_empty() {
            return "/".to_string();
        }
        return to.to_string();
    }
    if to.is_empty() {
        format!("/{}", rel_clean)
    } else if to.ends_with('/') {
        format!("{}{}", to, rel_clean)
    } else {
        format!("{}/{}", to, rel_clean)
    }
}

/// Applies a single normalized prefix rule on a forward-slash path with strict segment boundaries.
fn apply_normalized_prefix_rule(norm_path: &str, from: &str, to: &str) -> Option<String> {
    if from.is_empty() {
        return None;
    }
    if from == "/" {
        let rest = norm_path.strip_prefix('/')?;
        return Some(join_prefix_and_rel(to, rest));
    }
    if from.ends_with('/') {
        let rest = norm_path.strip_prefix(from)?;
        return Some(join_prefix_and_rel(to, rest));
    }
    if norm_path == from {
        return Some(to.to_string());
    }
    let rest = norm_path
        .strip_prefix(from)
        .and_then(|r| r.strip_prefix('/'))?;
    if rest.is_empty() {
        if to.is_empty() {
            return Some("/".to_string());
        }
        if to.ends_with('/') {
            return Some(to.to_string());
        }
        return Some(format!("{}/", to));
    }
    Some(join_prefix_and_rel(to, rest))
}

pub(super) fn compile_prefix_rules(rules: &[PathRule]) -> Vec<CompiledPrefixRule> {
    let mut compiled = Vec::with_capacity(rules.len());
    for r in rules {
        let from_prefix = normalize_prefix(&r.from_prefix);
        if from_prefix.is_empty() {
            continue;
        }
        let to_prefix = normalize_prefix(&r.to_prefix);
        compiled.push(CompiledPrefixRule {
            from_prefix,
            to_prefix,
        });
    }
    compiled
}

fn apply_compiled_regex_rules_in_place(
    cur: &mut String,
    matched: &mut bool,
    rules: &[CompiledRegexRule],
) {
    for rule in rules {
        if let Cow::Owned(replaced) = rule.regex.replace_all(cur, rule.replacement.as_str()) {
            *cur = replaced;
            *matched = true;
        }
    }
}

impl CompiledPathMappings {
    pub(super) fn compile(regex_rules: &[RegexMappingRule], prefix_rules: &[PathRule]) -> Self {
        Self {
            regex_rules: compile_regex_rules(regex_rules),
            prefix_rules: compile_prefix_rules(prefix_rules),
        }
    }

    pub(super) fn apply(&self, input: &str, shared_regex: &[CompiledRegexRule]) -> (String, bool) {
        let mut cur = input.replace('\\', "/");
        let mut matched = false;

        apply_compiled_regex_rules_in_place(&mut cur, &mut matched, shared_regex);

        if !self.regex_rules.is_empty() {
            if cur.contains('\\') {
                cur = cur.replace('\\', "/");
            }
            apply_compiled_regex_rules_in_place(&mut cur, &mut matched, &self.regex_rules);
        }

        // Normalize backslashes emitted by regex replacements before prefix matching.
        if cur.contains('\\') {
            cur = cur.replace('\\', "/");
        }
        for rule in &self.prefix_rules {
            if let Some(mapped) =
                apply_normalized_prefix_rule(&cur, &rule.from_prefix, &rule.to_prefix)
            {
                if mapped != cur {
                    matched = true;
                }
                return (mapped, matched);
            }
        }

        (cur, matched)
    }
}

pub(super) fn apply_prefix_rules(input: &str, rules: &[PathRule]) -> String {
    let norm = input.replace('\\', "/");
    for r in rules {
        let from = normalize_prefix(&r.from_prefix);
        if from.is_empty() {
            continue;
        }
        let to = normalize_prefix(&r.to_prefix);
        if let Some(mapped) = apply_normalized_prefix_rule(&norm, &from, &to) {
            return mapped;
        }
    }
    norm
}

/// Reverse-maps an Emby-side path back to a local path using the longest matching `to_prefix`.
pub(crate) fn reverse_apply_prefix_rules_with_score(
    input: &str,
    rules: &[PathRule],
) -> Option<(usize, String)> {
    let norm = input.replace('\\', "/");
    let mut best: Option<(usize, String)> = None;
    for r in rules {
        let to = normalize_prefix(&r.to_prefix);
        let from = normalize_prefix(&r.from_prefix);
        if to.is_empty() || from.is_empty() {
            continue;
        }
        if let Some(mapped) = apply_normalized_prefix_rule(&norm, &to, &from) {
            let score = to.len();
            if best
                .as_ref()
                .is_none_or(|(best_score, _)| score > *best_score)
            {
                best = Some((score, mapped));
            }
        }
    }
    best
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct EmbyWebhookServerHints<'a> {
    pub server_id_hint: Option<&'a str>,
    pub payload_server_id: Option<&'a str>,
    pub payload_server_name: Option<&'a str>,
    pub item_path: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum EmbyServerResolution<'a> {
    Matched(&'a EmbyServerConfig),
    ExplicitServerUnknown,
    None,
}

fn server_has_credentials(srv: &EmbyServerConfig) -> bool {
    !srv.host.trim().is_empty() && !srv.api_key.trim().is_empty()
}

pub(crate) fn extract_emby_webhook_server_hints<'a>(
    payload: &'a serde_json::Value,
    server_id_hint: Option<&'a str>,
) -> EmbyWebhookServerHints<'a> {
    let payload_server_id = payload
        .pointer("/Server/Id")
        .and_then(|v| v.as_str())
        .or_else(|| payload.get("ServerId").and_then(|v| v.as_str()));
    let payload_server_name = payload
        .pointer("/Server/Name")
        .and_then(|v| v.as_str())
        .or_else(|| payload.get("ServerName").and_then(|v| v.as_str()));
    let item_path = payload.pointer("/Item/Path").and_then(|v| v.as_str());
    EmbyWebhookServerHints {
        server_id_hint,
        payload_server_id,
        payload_server_name,
        item_path,
    }
}

/// Resolves the source Emby server for an inbound webhook in deterministic order:
/// query `server_id`, payload `Server.Id`/`ServerId`, payload `Server.Name`/`ServerName`,
/// and longest-prefix `path_mappings` match on `Item.Path`.
/// Returns `ExplicitServerUnknown` when a non-empty query `server_id` does not match
/// any enabled server, so callers can avoid cross-server fallback lookups.
pub(crate) fn resolve_emby_webhook_server<'a>(
    servers: &'a [EmbyServerConfig],
    hints: EmbyWebhookServerHints<'_>,
) -> EmbyServerResolution<'a> {
    let enabled_servers: Vec<&'a EmbyServerConfig> = servers.iter().filter(|s| s.enabled).collect();
    let query_id = hints
        .server_id_hint
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(qid) = query_id {
        return match enabled_servers
            .iter()
            .copied()
            .find(|s| s.id.trim().eq_ignore_ascii_case(qid))
        {
            Some(srv) => EmbyServerResolution::Matched(srv),
            None => EmbyServerResolution::ExplicitServerUnknown,
        };
    }

    if enabled_servers.is_empty() {
        return EmbyServerResolution::None;
    }

    let meta_id = hints
        .payload_server_id
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(mid) = meta_id {
        if let Some(srv) = enabled_servers
            .iter()
            .copied()
            .find(|s| s.id.trim().eq_ignore_ascii_case(mid))
        {
            return EmbyServerResolution::Matched(srv);
        }
    }

    let meta_name = hints
        .payload_server_name
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(mname) = meta_name {
        if let Some(srv) = enabled_servers
            .iter()
            .copied()
            .find(|s| s.name.trim().eq_ignore_ascii_case(mname))
        {
            return EmbyServerResolution::Matched(srv);
        }
    }

    let item_path = hints.item_path.map(str::trim).filter(|s| !s.is_empty());
    if let Some(path) = item_path {
        let mut best: Option<(usize, &'a EmbyServerConfig)> = None;
        for srv in enabled_servers {
            if let Some((score, _)) =
                reverse_apply_prefix_rules_with_score(path, &srv.path_mappings)
            {
                if best
                    .as_ref()
                    .is_none_or(|(best_score, _)| score > *best_score)
                {
                    best = Some((score, srv));
                }
            }
        }
        if let Some((_, srv)) = best {
            return EmbyServerResolution::Matched(srv);
        }
    }

    EmbyServerResolution::None
}

/// Resolves the target Emby server for `library.new` enrichment and notification links.
/// Falls back to the first enabled server with credentials only when no explicit query
/// `server_id` conflicts.
pub(crate) fn resolve_emby_enrichment_server<'a>(
    servers: &'a [EmbyServerConfig],
    hints: EmbyWebhookServerHints<'_>,
) -> EmbyServerResolution<'a> {
    match resolve_emby_webhook_server(servers, hints) {
        EmbyServerResolution::None => servers
            .iter()
            .find(|s| s.enabled && server_has_credentials(s))
            .map(EmbyServerResolution::Matched)
            .unwrap_or(EmbyServerResolution::None),
        other => other,
    }
}

/// Computes a stable server key for scoping debounced episode batches per Emby source server.
pub(crate) fn resolve_emby_aggregate_server_key(
    servers: &[EmbyServerConfig],
    hints: EmbyWebhookServerHints<'_>,
) -> String {
    match resolve_emby_enrichment_server(servers, hints) {
        EmbyServerResolution::Matched(srv) => {
            let id = srv.id.trim();
            if !id.is_empty() {
                format!("srv:{}", id.to_ascii_lowercase())
            } else {
                format!("host:{}", srv.host.trim().to_ascii_lowercase())
            }
        }
        EmbyServerResolution::ExplicitServerUnknown => {
            let qid = hints
                .server_id_hint
                .map(str::trim)
                .unwrap_or_default()
                .to_ascii_lowercase();
            format!("unknown:{}", qid)
        }
        EmbyServerResolution::None => String::new(),
    }
}

/// Reverse-maps an inbound Emby webhook item path across all enabled Emby servers.
/// Prioritizes any enabled server matched by query `server_id` or payload server metadata
/// before falling back to longest-prefix matching across all enabled servers.
pub(crate) fn reverse_map_emby_path(
    item_path: &str,
    servers: &[EmbyServerConfig],
    server_id_hint: Option<&str>,
    payload_server_id: Option<&str>,
    payload_server_name: Option<&str>,
) -> String {
    let enabled_servers: Vec<&EmbyServerConfig> = servers.iter().filter(|s| s.enabled).collect();
    if enabled_servers.is_empty() {
        return item_path.replace('\\', "/");
    }

    let has_explicit_server_id = server_id_hint.map(str::trim).is_some_and(|s| !s.is_empty());

    let hints = EmbyWebhookServerHints {
        server_id_hint,
        payload_server_id,
        payload_server_name,
        item_path: Some(item_path),
    };
    match resolve_emby_webhook_server(servers, hints) {
        EmbyServerResolution::ExplicitServerUnknown => {
            return item_path.replace('\\', "/");
        }
        EmbyServerResolution::Matched(srv) => {
            if let Some((_, mapped)) =
                reverse_apply_prefix_rules_with_score(item_path, &srv.path_mappings)
            {
                return mapped;
            }
            if has_explicit_server_id {
                return item_path.replace('\\', "/");
            }
        }
        EmbyServerResolution::None => {}
    }

    let mut best: Option<(usize, String)> = None;
    for srv in enabled_servers {
        if let Some((score, mapped)) =
            reverse_apply_prefix_rules_with_score(item_path, &srv.path_mappings)
        {
            if best
                .as_ref()
                .is_none_or(|(best_score, _)| score > *best_score)
            {
                best = Some((score, mapped));
            }
        }
    }

    best.map(|(_, mapped)| mapped)
        .unwrap_or_else(|| item_path.replace('\\', "/"))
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
            if let Cow::Owned(replaced) = re.replace_all(&cur, r.replacement.as_str()) {
                cur = replaced;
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
        validate_target_url(dispatcher, IntegrationTarget::MountProbe, sign_url).inspect_err(
            |e| {
                tracing::warn!(
                    rule = %rule.name,
                    error = %e,
                    "Remote mount probe blocked by outbound policy"
                );
            },
        )?;
        let req = dispatcher
            .lan_client
            .get(sign_url)
            .timeout(Duration::from_secs(12));
        let (resp, mut pending_metric) = send_measured_deferred(IntegrationTarget::MountProbe, req)
            .await
            .map_err(|e| {
                let sanitized = e.without_url();
                tracing::warn!(
                    rule = %rule.name,
                    error = %sanitized,
                    "Remote mount probe request failed"
                );
                sanitized
            })?;
        let status = resp.status();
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
