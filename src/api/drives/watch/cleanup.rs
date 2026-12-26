use crate::models::GoogleAccount;

pub(super) async fn stop_watch_channel_best_effort(
    coord: &crate::engine::SyncCoordinator,
    acc: &GoogleAccount,
    drive_id: &str,
    channel_id: &str,
    resource_id: &str,
    warn_message: &'static str,
) {
    if channel_id.is_empty() || resource_id.is_empty() {
        return;
    }
    if let Err(stop_err) = coord
        .gdrive
        .drive()
        .stop_watch_channel_interactive(acc, channel_id, resource_id)
        .await
    {
        tracing::warn!(
            drive_id = %drive_id,
            channel_id = %channel_id,
            error = %stop_err,
            "{warn_message}"
        );
    }
}

pub(crate) async fn stop_cleared_watch_targets(
    coord: &crate::engine::SyncCoordinator,
    targets: &[crate::db::ClearedWatchTarget],
) {
    for target in targets {
        crate::engine::clear_watch_renewal_throttle(coord, &target.drive_id);
        coord.clear_watch_health(&target.drive_id);
        if target.watch.channel_id.is_empty() || target.watch.resource_id.is_empty() {
            continue;
        }
        let Some(acc) = target.account.as_ref() else {
            tracing::warn!(
                drive_id = %target.drive_id,
                account_id = %target.watch.account_id,
                channel_id = %target.watch.channel_id,
                "Skipping remote watch channel teardown because owning account record was unavailable"
            );
            continue;
        };
        if let Err(err) = coord
            .gdrive
            .drive()
            .stop_watch_channel_interactive(
                acc,
                &target.watch.channel_id,
                &target.watch.resource_id,
            )
            .await
        {
            tracing::warn!(
                drive_id = %target.drive_id,
                account_id = %acc.id,
                channel_id = %target.watch.channel_id,
                error = %err,
                "Best-effort remote watch channel teardown failed after local cleanup"
            );
        }
    }
}
