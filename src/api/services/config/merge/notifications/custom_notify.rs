use super::super::merge_field;
use crate::api::config::{merge_preserved_headers, target_origin_matches};
use crate::models::CustomMessageNotifyConfig;

pub(super) fn merge_custom_notify_diff(
    live: &mut CustomMessageNotifyConfig,
    prep: CustomMessageNotifyConfig,
    existing: &CustomMessageNotifyConfig,
    raw: CustomMessageNotifyConfig,
) {
    let prev_live_cn_url = live.url.clone();
    let cn_url_changed = prep.url != existing.url;
    merge_field(&mut live.enabled, prep.enabled, &existing.enabled);
    merge_field(&mut live.name, prep.name, &existing.name);
    merge_field(&mut live.method, prep.method, &existing.method);
    if cn_url_changed {
        live.url = prep.url;
    }
    if prep.headers != existing.headers || cn_url_changed {
        let mut next_headers = raw.headers;
        if target_origin_matches(&live.url, &prev_live_cn_url) {
            merge_preserved_headers(&mut next_headers, &live.headers);
        }
        live.headers = next_headers;
    }
    merge_field(
        &mut live.body_template,
        prep.body_template,
        &existing.body_template,
    );
}
