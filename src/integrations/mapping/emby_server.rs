use crate::models::EmbyServerConfig;

use super::rules::reverse_apply_prefix_rules_with_score;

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
