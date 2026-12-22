use crate::models::{
    AppConfig, CustomMessageNotifyConfig, DownstreamChangeEvent, SyncExecutionStats,
    TelegramChannelConfig, WeChatChannelConfig,
};
use anyhow::Result;
use reqwest::Client;

use super::IntegrationDispatcher;
use crate::integrations::{
    http, notifications, notify_queue, wechat, DeferredEmbyBatchInput, DispatchReport,
    EmbyMediaNotifyCard,
};

impl IntegrationDispatcher {
    pub fn format_tree_summary(
        title: &str,
        stats: &SyncExecutionStats,
        events: &[DownstreamChangeEvent],
    ) -> String {
        notifications::format_tree_summary(title, stats, events)
    }

    pub async fn broadcast_notification_report(
        &self,
        cfg: &AppConfig,
        proxy_client: &Client,
        category: &str,
        title: &str,
        content: &str,
    ) -> DispatchReport {
        notifications::broadcast_notification_report(
            self,
            cfg,
            proxy_client,
            category,
            title,
            content,
        )
        .await
    }

    pub async fn broadcast_notification(
        &self,
        cfg: &AppConfig,
        proxy_client: &Client,
        category: &str,
        title: &str,
        content: &str,
    ) -> Vec<String> {
        notifications::broadcast_notification(self, cfg, proxy_client, category, title, content)
            .await
    }

    pub async fn broadcast_sync_notification(
        &self,
        cfg: &AppConfig,
        proxy_client: &Client,
        category: &str,
        title: &str,
        stats: &SyncExecutionStats,
        events: &[DownstreamChangeEvent],
    ) -> Vec<String> {
        notifications::broadcast_sync_notification(
            self,
            cfg,
            proxy_client,
            category,
            title,
            stats,
            events,
        )
        .await
    }

    pub fn enqueue_emby_media_notification(
        &self,
        cfg: AppConfig,
        proxy_client: Client,
        card: EmbyMediaNotifyCard,
    ) {
        notify_queue::enqueue_emby_media_with_debounce(self, cfg, proxy_client, card);
    }

    pub(crate) fn enqueue_deferred_emby_media_notification(&self, input: DeferredEmbyBatchInput) {
        notify_queue::enqueue_deferred_emby_media_with_debounce(self, input);
    }

    #[allow(dead_code)]
    pub fn enqueue_notification(
        &self,
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        content: String,
    ) {
        notify_queue::enqueue_notify_job(
            self,
            notify_queue::QueuedNotifyJob::Generic {
                cfg,
                proxy_client,
                category,
                title,
                content,
            },
        );
    }

    #[allow(dead_code)]
    pub fn enqueue_sync_notification(
        &self,
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        stats: SyncExecutionStats,
        events: Vec<DownstreamChangeEvent>,
    ) {
        notify_queue::enqueue_notify_job(
            self,
            notify_queue::QueuedNotifyJob::Sync {
                cfg,
                proxy_client,
                category,
                title,
                stats: Box::new(stats),
                events,
            },
        );
    }

    pub async fn send_telegram_test(
        &self,
        client: &Client,
        tg: &TelegramChannelConfig,
        title: &str,
        content: &str,
    ) -> Result<String> {
        notifications::send_telegram_test(self, client, tg, title, content).await
    }

    pub async fn send_telegram_studio_test(
        &self,
        client: &Client,
        tg: &TelegramChannelConfig,
        event: &str,
        scenario: &str,
        mode_override: Option<&str>,
    ) -> Result<String> {
        notifications::send_telegram_studio_test(self, client, tg, event, scenario, mode_override)
            .await
    }

    pub async fn broadcast_emby_media_notification(
        &self,
        cfg: &AppConfig,
        proxy_client: &Client,
        card: &EmbyMediaNotifyCard,
    ) -> Vec<String> {
        notifications::broadcast_emby_media_notification(self, cfg, proxy_client, card).await
    }

    pub async fn send_telegram(
        &self,
        client: &Client,
        tg: &TelegramChannelConfig,
        text: &str,
    ) -> Result<String> {
        notifications::send_telegram(self, client, tg, text).await
    }

    pub async fn send_wechat(&self, wc: &WeChatChannelConfig, text: &str) -> Result<String> {
        wechat::send_wechat(self, wc, text).await
    }

    pub async fn send_wechat_test(
        &self,
        wc: &WeChatChannelConfig,
        title: &str,
        content: &str,
    ) -> Result<String> {
        let plain = format!("{}\n{}", title, content);
        let payload = wechat::build_wechat_generic_payload(wc, "test", title, content, &plain);
        wechat::send_wechat_payload_with_policy(self, wc, &payload, http::RetryPolicy::no_retry())
            .await
    }

    pub async fn send_custom_notify(
        &self,
        cm: &CustomMessageNotifyConfig,
        title: &str,
        content: &str,
    ) -> Result<String> {
        notifications::send_custom_notify(self, cm, title, content).await
    }
}
