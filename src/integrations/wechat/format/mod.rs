mod emby;
mod generic;
mod sync;

#[cfg(test)]
pub(in crate::integrations) use emby::build_wechat_emby_payload;
pub(in crate::integrations) use emby::build_wechat_emby_payload_with_mp;
pub(in crate::integrations) use generic::build_wechat_generic_payload;
pub(in crate::integrations) use sync::build_wechat_sync_payload;

use crate::models::WeChatChannelConfig;

fn wechat_mode_kind(wc: &WeChatChannelConfig) -> &str {
    match wc.msg_type.trim().to_ascii_lowercase().as_str() {
        "text" => "text",
        "markdown" => "markdown",
        "news" => "news",
        _ => "auto",
    }
}
