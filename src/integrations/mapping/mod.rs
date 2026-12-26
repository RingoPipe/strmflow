mod emby_server;
mod mount_probe;
mod normalize;
mod rules;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use emby_server::EmbyWebhookServerHints;
pub(crate) use emby_server::{
    extract_emby_webhook_server_hints, resolve_emby_aggregate_server_key,
    resolve_emby_enrichment_server, resolve_emby_webhook_server, reverse_map_emby_path,
    EmbyServerResolution,
};
pub(super) use mount_probe::{
    check_mount_rule_with_policy_and_timeout, check_mount_rule_with_timeout, InFlightLocalProbes,
};
#[cfg(test)]
pub(super) use mount_probe::{
    probe_local_outcome_with_timeout, probe_local_with_timeout, LocalProbeOutcome,
};
pub(super) use normalize::parent_dir_str;
#[cfg(test)]
pub(super) use rules::compile_prefix_rules;
pub(crate) use rules::reverse_apply_prefix_rules_with_score;
pub(super) use rules::{
    apply_combined_mappings, apply_prefix_rules, apply_regex_rules, compile_regex_rules,
    CompiledPathMappings, CompiledRegexRule,
};
