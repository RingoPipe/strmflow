use super::super::super::ApiState;
use super::super::format_uptime;
use super::types::OverviewResp;
use crate::integrations::IntegrationDispatcher;
use crate::models::{DashboardMediaResp, MediaActivityRecord};
use anyhow::Result;
use std::collections::HashMap;

pub(super) type TitlePosterMap = HashMap<String, (String, Option<String>)>;

pub(super) async fn collect_overview(st: &ApiState, summary: bool) -> Result<OverviewResp> {
    let warn_hours = if summary {
        0
    } else {
        match st.coord.db.load_config() {
            Ok(c) => c.health_monitor.watch_expiry_warn_hours,
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "collect_overview failed to load configuration; falling back to default watch_expiry_warn_hours"
                );
                12
            }
        }
    };
    let warn_window_ms =
        i64::try_from(warn_hours.saturating_mul(3600).saturating_mul(1000)).unwrap_or(i64::MAX);
    let max_expiration_ms = chrono::Utc::now()
        .timestamp_millis()
        .saturating_add(warn_window_ms);
    let (counts, history, expiring_watches, recent_failed_workflows) = st
        .coord
        .db
        .run_blocking(move |db| {
            let counts = db.get_overview_counts()?;
            let (history, expiring_watches, recent_failed_workflows) = if summary {
                (Vec::new(), Vec::new(), 0)
            } else {
                let history = db.list_history(15)?;
                let expiring_watches = match db.list_expiring_watch_drives(max_expiration_ms) {
                    Ok(watches) => watches,
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            "collect_overview failed to query expiring watch drives"
                        );
                        Vec::new()
                    }
                };
                let failed_wf = match db.count_recent_failed_workflows(24) {
                    Ok(count) => count,
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            "collect_overview failed to count recent failed workflows"
                        );
                        0
                    }
                };
                (history, expiring_watches, failed_wf)
            };
            Ok((counts, history, expiring_watches, recent_failed_workflows))
        })
        .await?;
    let up_secs = st.coord.started_at.elapsed().as_secs();
    let (active_jobs, failed_mounts, watch_alerts) = if summary {
        (Vec::new(), Vec::new(), Vec::new())
    } else {
        (
            st.coord.list_active_jobs(),
            st.coord.failed_mount_probes(),
            st.coord.collect_watch_alerts(&expiring_watches, warn_hours),
        )
    };

    Ok(OverviewResp {
        total_accounts: counts.total_accounts,
        total_drives: counts.total_drives,
        total_indexed_nodes: counts.total_indexed_nodes,
        total_tasks: counts.total_tasks,
        enabled_tasks: counts.enabled_tasks,
        active_watches: counts.active_watches,
        pending_approvals: counts.pending_approvals,
        today_completed_tasks: counts.today_completed_tasks,
        history_completed_tasks: counts.history_completed_tasks,
        uptime_seconds: up_secs,
        uptime_display: format_uptime(up_secs),
        recent_history: history,
        active_jobs,
        failed_mounts,
        watch_alerts,
        recent_failed_workflows,
    })
}

pub(super) fn enrich_media_activities(
    recent_added: &mut [MediaActivityRecord],
    recent_deleted: &mut [MediaActivityRecord],
    movie_rename_format: &str,
    tv_rename_format: &str,
    title_poster_map: Option<&TitlePosterMap>,
) {
    for rec in recent_added.iter_mut().chain(recent_deleted.iter_mut()) {
        rec.release_summary = crate::models::build_activity_release_summary(
            rec,
            movie_rename_format,
            tv_rename_format,
        );
        if let Some(poster_map) = title_poster_map {
            let key = IntegrationDispatcher::normalize_media_title_key(&rec.media_title);
            if let Some((poster, web_url)) = poster_map.get(&key) {
                rec.poster_url = Some(poster.clone());
                rec.emby_web_url = web_url.clone();
            }
        }
    }
}

pub(super) async fn collect_dashboard_media_without_emby(
    st: &ApiState,
    activity_limit: usize,
) -> Result<DashboardMediaResp> {
    let (mut recent_added, mut recent_deleted) = st
        .coord
        .db
        .run_blocking(move |db| {
            let recent_added = db.list_media_activities(&["added", "updated"], activity_limit)?;
            let recent_deleted =
                db.list_media_activities(&["deleted", "folder_deleted", "spared"], activity_limit)?;
            Ok((recent_added, recent_deleted))
        })
        .await?;

    let mut emby_cache_hit = false;
    match st.coord.db.load_config() {
        Ok(cfg) => {
            let title_poster_map = st
                .coord
                .dispatcher
                .peek_cached_emby_title_posters(&cfg.emby_servers, 16);
            if title_poster_map.is_some() {
                emby_cache_hit = cfg.emby_servers.iter().any(|s| s.enabled);
            }
            enrich_media_activities(
                &mut recent_added,
                &mut recent_deleted,
                &cfg.moviepilot.movie_rename_format,
                &cfg.moviepilot.tv_rename_format,
                title_poster_map.as_ref(),
            );
        }
        Err(err) => {
            tracing::warn!(
                error = %err,
                "collect_dashboard_media_without_emby failed to load configuration; skipping enrichment"
            );
        }
    }

    Ok(DashboardMediaResp {
        emby_connected: emby_cache_hit,
        emby_summaries: Vec::new(),
        latest_items: Vec::new(),
        recent_added,
        recent_deleted,
        today_added_count: 0,
        today_deleted_count: 0,
    })
}

pub(super) async fn collect_dashboard_media_with_emby(
    st: &ApiState,
    activity_limit: usize,
    force: bool,
) -> Result<DashboardMediaResp> {
    let cfg = st.coord.db.load_config()?;
    let (emby_summaries, latest_items, title_poster_map) = st
        .coord
        .dispatcher
        .fetch_emby_dashboard_snapshot_cached(&cfg.emby_servers, 16, force)
        .await;

    let (mut recent_added, mut recent_deleted, (today_added_count, today_deleted_count)) = st
        .coord
        .db
        .run_blocking(move |db| {
            let recent_added = db.list_media_activities(&["added", "updated"], activity_limit)?;
            let recent_deleted =
                db.list_media_activities(&["deleted", "folder_deleted", "spared"], activity_limit)?;
            let counts = db.count_today_media_activities()?;
            Ok((recent_added, recent_deleted, counts))
        })
        .await?;

    enrich_media_activities(
        &mut recent_added,
        &mut recent_deleted,
        &cfg.moviepilot.movie_rename_format,
        &cfg.moviepilot.tv_rename_format,
        Some(&title_poster_map),
    );

    Ok(DashboardMediaResp {
        emby_connected: !emby_summaries.is_empty(),
        emby_summaries,
        latest_items,
        recent_added,
        recent_deleted,
        today_added_count,
        today_deleted_count,
    })
}

pub(super) fn poster_cache_control(valid_tag: Option<&str>) -> &'static str {
    if valid_tag.is_some() {
        "private, max-age=604800, immutable"
    } else {
        "private, max-age=3600, stale-while-revalidate=600"
    }
}
