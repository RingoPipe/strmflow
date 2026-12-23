use crate::integrations::{
    extract_emby_webhook_server_hints, resolve_emby_enrichment_server, EmbyServerResolution,
};
use crate::models::EmbyServerConfig;

pub(in super::super) fn resolve_emby_enrichment_target<'a>(
    servers: &'a [EmbyServerConfig],
    payload: &serde_json::Value,
    server_id_hint: Option<&str>,
) -> (Option<&'a EmbyServerConfig>, &'a str) {
    let hints = extract_emby_webhook_server_hints(payload, server_id_hint);
    match resolve_emby_enrichment_server(servers, hints) {
        EmbyServerResolution::Matched(srv) => {
            let api_srv =
                (!srv.host.trim().is_empty() && !srv.api_key.trim().is_empty()).then_some(srv);
            (api_srv, srv.public_host.as_str())
        }
        EmbyServerResolution::ExplicitServerUnknown => (None, ""),
        EmbyServerResolution::None => {
            let public_link = servers
                .iter()
                .find(|s| s.enabled)
                .map(|s| s.public_host.as_str())
                .unwrap_or("");
            (None, public_link)
        }
    }
}

pub(crate) fn select_emby_public_link_for_webhook<'a>(
    servers: &'a [EmbyServerConfig],
    payload: &serde_json::Value,
    server_id_hint: Option<&str>,
) -> &'a str {
    resolve_emby_enrichment_target(servers, payload, server_id_hint).1
}
