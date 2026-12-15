use super::notifications::{
    broadcast_emby_media_notification, broadcast_notification, broadcast_sync_notification,
    EmbyMediaNotifyCard,
};
use super::IntegrationDispatcher;
use crate::models::{AppConfig, DownstreamChangeEvent, SyncExecutionStats};
use parking_lot::Mutex;
use reqwest::Client;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const NOTIFY_QUEUE_CAPACITY: usize = 512;
const AGGREGATOR_MAX_WAIT: Duration = Duration::from_secs(45);

pub(crate) enum QueuedNotifyJob {
    Generic {
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        content: String,
    },
    Sync {
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        stats: Box<SyncExecutionStats>,
        events: Vec<DownstreamChangeEvent>,
    },
    EmbyMedia {
        cfg: AppConfig,
        proxy_client: Client,
        card: Box<EmbyMediaNotifyCard>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct EmbyAggregateKey {
    series_key: String,
    season_number: u32,
}

struct PendingEmbyBatch {
    cfg: AppConfig,
    proxy_client: Client,
    card: EmbyMediaNotifyCard,
    episodes: BTreeSet<u32>,
    first_seen: Instant,
    deadline: Instant,
    generation: u64,
}

#[derive(Default)]
pub(crate) struct NotifyRuntime {
    queue_tx: Mutex<Option<mpsc::Sender<QueuedNotifyJob>>>,
    emby_batches: Arc<Mutex<HashMap<EmbyAggregateKey, PendingEmbyBatch>>>,
}

pub(crate) fn format_episode_set(season: u32, episodes: &BTreeSet<u32>) -> String {
    if episodes.is_empty() {
        return format!("S{:02}", season);
    }
    let ordered: Vec<u32> = episodes.iter().copied().collect();
    if ordered.len() == 1 {
        return format!("S{:02} E{:02}", season, ordered[0]);
    }
    let mut ranges: Vec<String> = Vec::new();
    let mut start = ordered[0];
    let mut prev = ordered[0];
    for &ep in ordered.iter().skip(1) {
        if ep == prev + 1 {
            prev = ep;
        } else {
            if start == prev {
                ranges.push(format!("E{:02}", start));
            } else {
                ranges.push(format!("E{:02}-E{:02}", start, prev));
            }
            start = ep;
            prev = ep;
        }
    }
    if start == prev {
        ranges.push(format!("E{:02}", start));
    } else {
        ranges.push(format!("E{:02}-E{:02}", start, prev));
    }
    format!("S{:02} {}", season, ranges.join(", "))
}

pub(crate) fn merge_emby_cards(base: &mut EmbyMediaNotifyCard, incoming: &EmbyMediaNotifyCard) {
    if base.overview.is_empty() && !incoming.overview.is_empty() {
        base.overview = incoming.overview.clone();
    }
    if base.rating.is_none() && incoming.rating.is_some() {
        base.rating = incoming.rating;
    }
    if base.library_name.is_empty() && !incoming.library_name.is_empty() {
        base.library_name = incoming.library_name.clone();
    }
    if base.tmdb_id.is_empty() && !incoming.tmdb_id.is_empty() {
        base.tmdb_id = incoming.tmdb_id.clone();
    }
    if base.imdb_id.is_empty() && !incoming.imdb_id.is_empty() {
        base.imdb_id = incoming.imdb_id.clone();
    }
    if base.poster_bytes.is_none() && incoming.poster_bytes.is_some() {
        base.poster_bytes = incoming.poster_bytes.clone();
        base.poster_content_type = incoming.poster_content_type;
    }
    if base.public_link.is_empty() && !incoming.public_link.is_empty() {
        base.public_link = incoming.public_link.clone();
    }
    if base.resolution.is_empty() && !incoming.resolution.is_empty() {
        base.resolution = incoming.resolution.clone();
    }
    if base.media_source.is_empty() && !incoming.media_source.is_empty() {
        base.media_source = incoming.media_source.clone();
    }
    if base.video_codec.is_empty() && !incoming.video_codec.is_empty() {
        base.video_codec = incoming.video_codec.clone();
    }
    if base.hdr_range.is_empty() && !incoming.hdr_range.is_empty() {
        base.hdr_range = incoming.hdr_range.clone();
    }
    if base.bit_depth.is_empty() && !incoming.bit_depth.is_empty() {
        base.bit_depth = incoming.bit_depth.clone();
    }
    if base.audio_codec.is_empty() && !incoming.audio_codec.is_empty() {
        base.audio_codec = incoming.audio_codec.clone();
    }
    if base.release_group.is_empty() && !incoming.release_group.is_empty() {
        base.release_group = incoming.release_group.clone();
    }
    if base.language.is_empty() && !incoming.language.is_empty() {
        base.language = incoming.language.clone();
    }
    if !incoming.timestamp.is_empty() {
        base.timestamp = incoming.timestamp.clone();
    }
}

fn ensure_queue_sender(dispatcher: &IntegrationDispatcher) -> mpsc::Sender<QueuedNotifyJob> {
    let mut guard = dispatcher.notify_runtime.queue_tx.lock();
    if let Some(tx) = guard.as_ref() {
        if !tx.is_closed() {
            return tx.clone();
        }
    }
    let (tx, mut rx) = mpsc::channel::<QueuedNotifyJob>(NOTIFY_QUEUE_CAPACITY);
    let disp = dispatcher.clone();
    tokio::spawn(async move {
        while let Some(job) = rx.recv().await {
            match job {
                QueuedNotifyJob::Generic {
                    cfg,
                    proxy_client,
                    category,
                    title,
                    content,
                } => {
                    let _ = broadcast_notification(
                        &disp,
                        &cfg,
                        &proxy_client,
                        &category,
                        &title,
                        &content,
                    )
                    .await;
                }
                QueuedNotifyJob::Sync {
                    cfg,
                    proxy_client,
                    category,
                    title,
                    stats,
                    events,
                } => {
                    let _ = broadcast_sync_notification(
                        &disp,
                        &cfg,
                        &proxy_client,
                        &category,
                        &title,
                        &stats,
                        &events,
                    )
                    .await;
                }
                QueuedNotifyJob::EmbyMedia {
                    cfg,
                    proxy_client,
                    card,
                } => {
                    let _ =
                        broadcast_emby_media_notification(&disp, &cfg, &proxy_client, &card).await;
                }
            }
        }
    });
    *guard = Some(tx.clone());
    tx
}

pub(crate) fn enqueue_notify_job(dispatcher: &IntegrationDispatcher, job: QueuedNotifyJob) {
    let tx = ensure_queue_sender(dispatcher);
    if tx.try_send(job).is_err() {
        tracing::warn!(
            capacity = NOTIFY_QUEUE_CAPACITY,
            "Notification dispatch queue is full; dropping oldest/overflow message"
        );
    }
}

fn emby_aggregate_key(card: &EmbyMediaNotifyCard) -> Option<EmbyAggregateKey> {
    if card.media_kind != "episode" {
        return None;
    }
    let season = card.season_number?;
    if card.episode_numbers.is_empty() {
        return None;
    }
    let series_key = if !card.series_id.trim().is_empty() {
        format!("sid:{}", card.series_id.trim())
    } else if !card.tmdb_id.trim().is_empty() {
        format!("tmdb:{}", card.tmdb_id.trim())
    } else if !card.title.trim().is_empty() {
        format!("title:{}", card.title.trim().to_ascii_lowercase())
    } else {
        return None;
    };
    Some(EmbyAggregateKey {
        series_key,
        season_number: season,
    })
}

pub(crate) fn enqueue_emby_media_with_debounce(
    dispatcher: &IntegrationDispatcher,
    cfg: AppConfig,
    proxy_client: Client,
    card: EmbyMediaNotifyCard,
) {
    let window_secs = cfg.telegram.emby_aggregate_window_secs.min(30);
    let Some(key) = (window_secs > 0)
        .then(|| emby_aggregate_key(&card))
        .flatten()
    else {
        enqueue_notify_job(
            dispatcher,
            QueuedNotifyJob::EmbyMedia {
                cfg,
                proxy_client,
                card: Box::new(card),
            },
        );
        return;
    };

    let now = Instant::now();
    let window = Duration::from_secs(window_secs);
    let (sleep_dur, expected_gen) = {
        let mut map = dispatcher.notify_runtime.emby_batches.lock();
        let entry = map.entry(key.clone()).or_insert_with(|| PendingEmbyBatch {
            cfg: cfg.clone(),
            proxy_client: proxy_client.clone(),
            card: card.clone(),
            episodes: BTreeSet::new(),
            first_seen: now,
            deadline: now + window,
            generation: 0,
        });
        entry.cfg = cfg;
        entry.proxy_client = proxy_client;
        merge_emby_cards(&mut entry.card, &card);
        for &ep in &card.episode_numbers {
            entry.episodes.insert(ep);
        }
        entry.generation = entry.generation.wrapping_add(1);
        let max_deadline = entry.first_seen + AGGREGATOR_MAX_WAIT;
        entry.deadline = (now + window).min(max_deadline);
        let wait = entry.deadline.saturating_duration_since(now);
        (wait, entry.generation)
    };

    let disp = dispatcher.clone();
    tokio::spawn(async move {
        if !sleep_dur.is_zero() {
            tokio::time::sleep(sleep_dur).await;
        }
        let ready = {
            let mut map = disp.notify_runtime.emby_batches.lock();
            let should_flush = map
                .get(&key)
                .is_some_and(|b| b.generation == expected_gen || Instant::now() >= b.deadline);
            if should_flush {
                map.remove(&key)
            } else {
                None
            }
        };
        if let Some(mut batch) = ready {
            if !batch.episodes.is_empty() {
                batch.card.episode_label = format_episode_set(key.season_number, &batch.episodes);
                batch.card.episode_numbers = batch.episodes.into_iter().collect();
            }
            enqueue_notify_job(
                &disp,
                QueuedNotifyJob::EmbyMedia {
                    cfg: batch.cfg,
                    proxy_client: batch.proxy_client,
                    card: Box::new(batch.card),
                },
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_episode_set_collapses_contiguous_ranges() {
        let eps = BTreeSet::from([1, 2, 3, 5, 7, 8]);
        assert_eq!(format_episode_set(1, &eps), "S01 E01-E03, E05, E07-E08");

        let single = BTreeSet::from([9]);
        assert_eq!(format_episode_set(2, &single), "S02 E09");
    }
}
