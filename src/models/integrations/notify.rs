use super::common::{redacted_secret_str, RedactedHeaders};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeChatChannelConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_wechat_mode")]
    pub mode: String, // "app" | "webhook_bot"
    #[serde(default)]
    pub corpid: String,
    #[serde(default)]
    pub appsecret: String,
    #[serde(default)]
    pub agentid: String,
    #[serde(default = "default_touser")]
    pub touser: String,
    #[serde(default = "default_wechat_proxy")]
    pub proxy_url: String,
    #[serde(default)]
    pub bot_webhook_key: String,
    #[serde(default = "crate::models::default_true")]
    pub notify_realtime_strm: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_sync_task: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_circuit_breaker: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_emby_event: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_system_health: bool,
    #[serde(default)]
    pub filter_words: String,
    #[serde(default = "default_wechat_msg_type")]
    pub msg_type: String, // "auto" | "markdown" | "news" | "text"
    #[serde(default)]
    pub default_pic_url: String,
    #[serde(default)]
    pub default_link_url: String,
}

impl fmt::Debug for WeChatChannelConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WeChatChannelConfig")
            .field("enabled", &self.enabled)
            .field("mode", &self.mode)
            .field("corpid", &self.corpid)
            .field("appsecret", &redacted_secret_str(&self.appsecret))
            .field("agentid", &self.agentid)
            .field("touser", &self.touser)
            .field("proxy_url", &self.proxy_url)
            .field(
                "bot_webhook_key",
                &redacted_secret_str(&self.bot_webhook_key),
            )
            .field("notify_realtime_strm", &self.notify_realtime_strm)
            .field("notify_sync_task", &self.notify_sync_task)
            .field("notify_circuit_breaker", &self.notify_circuit_breaker)
            .field("notify_emby_event", &self.notify_emby_event)
            .field("notify_system_health", &self.notify_system_health)
            .field("filter_words", &self.filter_words)
            .field("msg_type", &self.msg_type)
            .field("default_pic_url", &self.default_pic_url)
            .field("default_link_url", &self.default_link_url)
            .finish()
    }
}

fn default_wechat_mode() -> String {
    "app".to_string()
}

fn default_wechat_msg_type() -> String {
    "auto".to_string()
}

fn default_touser() -> String {
    "@all".to_string()
}

fn default_wechat_proxy() -> String {
    "https://qyapi.weixin.qq.com".to_string()
}

impl Default for WeChatChannelConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: default_wechat_mode(),
            corpid: String::new(),
            appsecret: String::new(),
            agentid: String::new(),
            touser: default_touser(),
            proxy_url: default_wechat_proxy(),
            bot_webhook_key: String::new(),
            notify_realtime_strm: true,
            notify_sync_task: true,
            notify_circuit_breaker: true,
            notify_emby_event: true,
            notify_system_health: true,
            filter_words: String::new(),
            msg_type: default_wechat_msg_type(),
            default_pic_url: String::new(),
            default_link_url: String::new(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomMessageNotifyConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_custom_notify_name")]
    pub name: String,
    #[serde(default = "default_post_method")]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default = "default_msg_template")]
    pub body_template: String,
    #[serde(default = "crate::models::default_true")]
    pub notify_realtime_strm: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_sync_task: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_circuit_breaker: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_emby_event: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_system_health: bool,
}

impl fmt::Debug for CustomMessageNotifyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomMessageNotifyConfig")
            .field("enabled", &self.enabled)
            .field("name", &self.name)
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &RedactedHeaders(&self.headers))
            .field("body_template", &self.body_template)
            .field("notify_realtime_strm", &self.notify_realtime_strm)
            .field("notify_sync_task", &self.notify_sync_task)
            .field("notify_circuit_breaker", &self.notify_circuit_breaker)
            .field("notify_emby_event", &self.notify_emby_event)
            .field("notify_system_health", &self.notify_system_health)
            .finish()
    }
}

fn default_custom_notify_name() -> String {
    "自定义推送 (Bark / 飞书 / Gotify)".to_string()
}

fn default_post_method() -> String {
    "POST".to_string()
}

fn default_msg_template() -> String {
    r#"{"title": "{{title}}", "content": "{{content}}"}"#.to_string()
}

impl Default for CustomMessageNotifyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            name: default_custom_notify_name(),
            method: default_post_method(),
            url: String::new(),
            headers: HashMap::new(),
            body_template: default_msg_template(),
            notify_realtime_strm: true,
            notify_sync_task: true,
            notify_circuit_breaker: true,
            notify_emby_event: true,
            notify_system_health: true,
        }
    }
}
