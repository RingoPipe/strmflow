mod custom_notify;
mod telegram;
mod wechat;

use crate::models::{AppConfig, CustomMessageNotifyConfig, WeChatChannelConfig};

pub(super) use telegram::merge_telegram_diff;

pub(super) fn merge_wechat_and_custom_notify_diff(
    live: &mut AppConfig,
    prep_wechat: WeChatChannelConfig,
    prep_custom_notify: CustomMessageNotifyConfig,
    existing: &AppConfig,
    raw_wechat: &WeChatChannelConfig,
    raw_custom_notify: CustomMessageNotifyConfig,
) {
    wechat::merge_wechat_diff(&mut live.wechat, prep_wechat, &existing.wechat, raw_wechat);
    custom_notify::merge_custom_notify_diff(
        &mut live.custom_notify,
        prep_custom_notify,
        &existing.custom_notify,
        raw_custom_notify,
    );
}
