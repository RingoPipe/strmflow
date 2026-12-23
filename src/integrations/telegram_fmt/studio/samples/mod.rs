mod alert;
mod emby_event;
mod realtime_strm;
mod sync_task;

use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};
use chrono::Local;

pub struct TelegramStudioSample {
    pub scenario: &'static str,
    pub label: &'static str,
    pub sync_stats: Option<SyncExecutionStats>,
    pub sync_events: Vec<DownstreamChangeEvent>,
    pub emby_card: Option<EmbyMediaNotifyCard>,
    pub generic_title: String,
    pub generic_content: String,
}

pub fn build_telegram_studio_samples(event: &str) -> Vec<TelegramStudioSample> {
    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    match event {
        "realtime_strm" => realtime_strm::build_realtime_strm_samples(),
        "sync_task" => sync_task::build_sync_task_samples(),
        "emby_event" => emby_event::build_emby_event_samples(&now_str),
        _ => alert::build_alert_samples(),
    }
}
