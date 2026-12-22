use super::super::client::build_github_client_with_policy;
use super::super::github::{fetch_latest_dev, fetch_latest_stable};
use super::super::types::UpdateStatusSnapshot;
use super::UpdateManager;
use crate::models::AppConfig;
use crate::outbound::OutboundPolicy;
use anyhow::Result;
use std::time::Instant;

impl UpdateManager {
    pub async fn check_for_updates(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
    ) -> Result<UpdateStatusSnapshot> {
        let started = Instant::now();
        let base_snap = self.status_snapshot(cfg, override_channel).await;
        let channel = crate::metrics::updater_channel_label(&base_snap.effective_channel);
        let policy = OutboundPolicy::from_config_and_env(
            cfg.server.block_private_outbound,
            &cfg.server.outbound_allowlist,
        );
        let client = match build_github_client_with_policy(cfg, policy.clone()) {
            Ok(client) => client,
            Err(err) => {
                let elapsed = started.elapsed();
                crate::metrics::record_updater_check(channel, "error", elapsed);
                tracing::warn!(
                    component = "updater",
                    channel = channel,
                    outcome = "error",
                    duration_ms = elapsed.as_millis() as u64,
                    error = %err,
                    "Self-update check failed while building HTTP client"
                );
                return Err(err);
            }
        };
        let check_res = if base_snap.effective_channel == "dev" {
            fetch_latest_dev(&self.github_api_base, &self.github_repo, &client, &policy).await
        } else {
            fetch_latest_stable(&self.github_api_base, &self.github_repo, &client, &policy).await
        };

        let elapsed = started.elapsed();
        match check_res {
            Ok(info) => {
                let outcome = if info.has_update {
                    "update_available"
                } else {
                    "up_to_date"
                };
                crate::metrics::record_updater_check(channel, outcome, elapsed);
                tracing::info!(
                    component = "updater",
                    channel = channel,
                    outcome = outcome,
                    latest_version = %info.latest_version,
                    has_update = info.has_update,
                    duration_ms = elapsed.as_millis() as u64,
                    "Self-update check completed"
                );
                self.cached_checks
                    .write()
                    .insert(base_snap.effective_channel.clone(), info);
                *self.last_error.write() = None;
                Ok(self.status_snapshot(cfg, override_channel).await)
            }
            Err(err) => {
                crate::metrics::record_updater_check(channel, "error", elapsed);
                tracing::warn!(
                    component = "updater",
                    channel = channel,
                    outcome = "error",
                    duration_ms = elapsed.as_millis() as u64,
                    error = %err,
                    "Self-update check failed"
                );
                *self.last_error.write() = Some(err.to_string());
                Err(err)
            }
        }
    }
}
