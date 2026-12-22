use super::super::super::emby::SpecsConsensus;
use super::super::super::notifications::EmbyMediaNotifyCard;
use crate::models::AppConfig;
use reqwest::Client;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(in super::super) struct DeferredEmbyEnrichment {
    pub(in super::super) payload: serde_json::Value,
    pub(in super::super) uploaded_image: Option<(Vec<u8>, &'static str)>,
    pub(in super::super) db: Option<crate::db::Database>,
    pub(in super::super) blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    pub(in super::super) local_cover_timeout: Option<Duration>,
    pub(in super::super) server_id_hint: Option<String>,
    pub(in super::super) extra_item_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in super::super) struct EmbyAggregateKey {
    pub(in super::super) server_key: String,
    pub(in super::super) series_key: String,
    pub(in super::super) season_number: u32,
}

pub(in super::super) struct PendingEmbyBatch {
    pub(in super::super) cfg: AppConfig,
    pub(in super::super) proxy_client: Client,
    pub(in super::super) card: EmbyMediaNotifyCard,
    pub(in super::super) specs_consensus: SpecsConsensus,
    pub(in super::super) episodes: BTreeSet<u32>,
    pub(in super::super) first_seen: Instant,
    pub(in super::super) deadline: Instant,
    pub(in super::super) generation: u64,
    pub(in super::super) enrichment: Option<DeferredEmbyEnrichment>,
}

pub(in super::super) struct InFlightEmbyBatchGuard {
    series_key: String,
    season_number: u32,
    episode_count: usize,
    armed: bool,
}

impl InFlightEmbyBatchGuard {
    pub(in super::super) fn new(key: &EmbyAggregateKey, batch: &PendingEmbyBatch) -> Self {
        Self {
            series_key: key.series_key.clone(),
            season_number: key.season_number,
            episode_count: batch.episodes.len(),
            armed: true,
        }
    }

    pub(in super::super) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for InFlightEmbyBatchGuard {
    fn drop(&mut self) {
        if self.armed {
            crate::metrics::record_notify_dropped("shutdown_timeout");
            tracing::warn!(
                series_key = %self.series_key,
                season_number = self.season_number,
                episode_count = self.episode_count,
                "Aborted in-flight Emby notification batch before enqueueing"
            );
        }
    }
}
