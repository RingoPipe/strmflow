mod emby_server;
mod mount_probe;
mod normalize;
mod rules;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(crate) use emby_server::EmbyWebhookServerHints;
pub(crate) use emby_server::{
    extract_emby_webhook_server_hints, resolve_emby_aggregate_server_key,
    resolve_emby_enrichment_server, resolve_emby_webhook_server, reverse_map_emby_path,
    EmbyServerResolution,
};
#[cfg(test)]
pub(super) use mount_probe::probe_local_with_timeout;
#[allow(unused_imports)]
pub(super) use mount_probe::{
    check_mount_rule_with_policy_and_timeout, check_mount_rule_with_timeout,
    probe_local_outcome_with_timeout, InFlightLocalProbes, LocalProbeOutcome, LocalProbeResult,
};
pub(super) use normalize::parent_dir_str;
pub(crate) use rules::reverse_apply_prefix_rules_with_score;
#[allow(unused_imports)]
pub(super) use rules::{
    apply_combined_mappings, apply_prefix_rules, apply_regex_rules, compile_prefix_rules,
    compile_regex_rules, CompiledPathMappings, CompiledPrefixRule, CompiledRegexRule,
};
