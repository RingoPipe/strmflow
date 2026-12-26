use super::super::merge_field;
use crate::api::config::wechat_origin_matches;
use crate::models::WeChatChannelConfig;

pub(super) fn merge_wechat_diff(
    live: &mut WeChatChannelConfig,
    prep: WeChatChannelConfig,
    existing: &WeChatChannelConfig,
    raw: &WeChatChannelConfig,
) {
    let prev_live_wc_proxy = live.proxy_url.clone();
    let wc_proxy_changed = prep.proxy_url != existing.proxy_url;
    merge_field(&mut live.enabled, prep.enabled, &existing.enabled);
    merge_field(&mut live.mode, prep.mode, &existing.mode);
    merge_field(&mut live.corpid, prep.corpid, &existing.corpid);
    merge_field(&mut live.agentid, prep.agentid, &existing.agentid);
    merge_field(&mut live.touser, prep.touser, &existing.touser);
    if wc_proxy_changed {
        live.proxy_url = prep.proxy_url;
    }
    let wc_origin_changed =
        wc_proxy_changed && !wechat_origin_matches(&live.proxy_url, &prev_live_wc_proxy);
    if !raw.appsecret.trim().is_empty()
        && (prep.appsecret != existing.appsecret || wc_origin_changed)
    {
        live.appsecret = raw.appsecret.clone();
    } else if wc_origin_changed {
        live.appsecret.clear();
    }
    if !raw.bot_webhook_key.trim().is_empty()
        && (prep.bot_webhook_key != existing.bot_webhook_key || wc_origin_changed)
    {
        live.bot_webhook_key = raw.bot_webhook_key.clone();
    } else if wc_origin_changed {
        live.bot_webhook_key.clear();
    }
    merge_field(
        &mut live.notify_realtime_strm,
        prep.notify_realtime_strm,
        &existing.notify_realtime_strm,
    );
    merge_field(
        &mut live.notify_sync_task,
        prep.notify_sync_task,
        &existing.notify_sync_task,
    );
    merge_field(
        &mut live.notify_circuit_breaker,
        prep.notify_circuit_breaker,
        &existing.notify_circuit_breaker,
    );
    merge_field(
        &mut live.notify_emby_event,
        prep.notify_emby_event,
        &existing.notify_emby_event,
    );
    merge_field(
        &mut live.notify_system_health,
        prep.notify_system_health,
        &existing.notify_system_health,
    );
    merge_field(
        &mut live.filter_words,
        prep.filter_words,
        &existing.filter_words,
    );
    merge_field(&mut live.msg_type, prep.msg_type, &existing.msg_type);
    merge_field(
        &mut live.default_pic_url,
        prep.default_pic_url,
        &existing.default_pic_url,
    );
    merge_field(
        &mut live.default_link_url,
        prep.default_link_url,
        &existing.default_link_url,
    );
}
