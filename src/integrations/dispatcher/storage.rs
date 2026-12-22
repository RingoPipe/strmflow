use crate::models::{
    AlistTarget, CloudStatusRule, DownstreamChangeEvent, OutboundWebhookConfig, PathRule,
    RcloneTarget, RegexMappingRule,
};
use anyhow::Result;
use std::time::Duration;

use super::IntegrationDispatcher;
use crate::integrations::{alist, mapping, rclone, webhooks, DispatchReport, RcloneRefreshHint};

impl IntegrationDispatcher {
    #[allow(dead_code)]
    pub fn apply_prefix_rules(input: &str, rules: &[PathRule]) -> String {
        mapping::apply_prefix_rules(input, rules)
    }

    #[allow(dead_code)]
    pub fn apply_regex_rules(input: &str, rules: &[RegexMappingRule]) -> (String, bool) {
        mapping::apply_regex_rules(input, rules)
    }

    pub fn apply_combined_mappings(
        input: &str,
        shared_regex: &[RegexMappingRule],
        own_regex: &[RegexMappingRule],
        prefix_rules: &[PathRule],
    ) -> (String, bool) {
        mapping::apply_combined_mappings(input, shared_regex, own_regex, prefix_rules)
    }

    #[allow(dead_code)]
    pub async fn check_mount_rule(&self, rule: &CloudStatusRule) -> Result<String> {
        self.check_mount_rule_with_timeout(rule, Duration::from_secs(12))
            .await
    }

    pub async fn check_mount_rule_with_policy(
        &self,
        rule: &CloudStatusRule,
        policy: crate::path_confinement::MountSignFilePolicy,
    ) -> Result<String> {
        self.check_mount_rule_with_policy_and_timeout(rule, policy, Duration::from_secs(12))
            .await
    }

    pub(crate) async fn check_mount_rule_with_timeout(
        &self,
        rule: &CloudStatusRule,
        local_timeout: Duration,
    ) -> Result<String> {
        mapping::check_mount_rule_with_timeout(self, rule, local_timeout).await
    }

    pub(crate) async fn check_mount_rule_with_policy_and_timeout(
        &self,
        rule: &CloudStatusRule,
        policy: crate::path_confinement::MountSignFilePolicy,
        local_timeout: Duration,
    ) -> Result<String> {
        mapping::check_mount_rule_with_policy_and_timeout(self, rule, Some(policy), local_timeout)
            .await
    }

    #[allow(dead_code)]
    pub fn plan_rclone_refreshes(
        shared_regex: &[RegexMappingRule],
        target: &RcloneTarget,
        hints: &[RcloneRefreshHint],
    ) -> Vec<(String, bool)> {
        rclone::plan_rclone_refreshes(shared_regex, target, hints)
    }

    pub async fn notify_rclone_report(
        &self,
        shared_regex: &[RegexMappingRule],
        targets: &[RcloneTarget],
        hints: &[RcloneRefreshHint],
        force_sync_wait: bool,
    ) -> DispatchReport {
        rclone::notify_rclone_report_with_control(
            self,
            shared_regex,
            targets,
            hints,
            force_sync_wait,
            None,
        )
        .await
    }

    pub async fn notify_rclone_report_with_control(
        &self,
        shared_regex: &[RegexMappingRule],
        targets: &[RcloneTarget],
        hints: &[RcloneRefreshHint],
        force_sync_wait: bool,
        ctrl: Option<&crate::job_control::JobControl>,
    ) -> DispatchReport {
        rclone::notify_rclone_report_with_control(
            self,
            shared_regex,
            targets,
            hints,
            force_sync_wait,
            ctrl,
        )
        .await
    }

    pub async fn notify_rclone(
        &self,
        shared_regex: &[RegexMappingRule],
        targets: &[RcloneTarget],
        hints: &[RcloneRefreshHint],
        force_sync_wait: bool,
    ) -> Vec<String> {
        rclone::notify_rclone(self, shared_regex, targets, hints, force_sync_wait).await
    }

    pub async fn test_or_full_refresh_rclone(
        &self,
        target: &RcloneTarget,
        full_refresh: bool,
    ) -> Result<String> {
        rclone::test_or_full_refresh_rclone(self, target, full_refresh).await
    }

    pub async fn full_refresh_rclone_targets_report(
        &self,
        targets: &[RcloneTarget],
    ) -> DispatchReport {
        rclone::full_refresh_rclone_targets_report(self, targets).await
    }

    pub async fn full_refresh_rclone_targets(&self, targets: &[RcloneTarget]) -> Vec<String> {
        rclone::full_refresh_rclone_targets(self, targets).await
    }

    #[allow(dead_code)]
    pub fn plan_alist_refreshes(
        target: &AlistTarget,
        cloud_full_paths: &[(String, bool)],
    ) -> Vec<String> {
        alist::plan_alist_refreshes(target, cloud_full_paths)
    }

    pub async fn notify_alist(
        &self,
        targets: &[AlistTarget],
        cloud_full_paths: &[(String, bool)],
    ) -> Vec<String> {
        alist::notify_alist(self, targets, cloud_full_paths).await
    }

    pub async fn test_alist(&self, target: &AlistTarget) -> Result<String> {
        alist::test_alist(self, target).await
    }

    #[allow(dead_code)]
    pub fn build_clouddrive2_compat_payload(
        events: &[DownstreamChangeEvent],
    ) -> Option<serde_json::Value> {
        webhooks::build_clouddrive2_compat_payload(events)
    }

    pub async fn notify_outbound_webhooks(
        &self,
        hooks: &[OutboundWebhookConfig],
        task_name: &str,
        drive_id: &str,
        events: &[DownstreamChangeEvent],
        protected_roots: &[String],
    ) -> Vec<String> {
        webhooks::notify_outbound_webhooks(
            self,
            hooks,
            task_name,
            drive_id,
            events,
            protected_roots,
        )
        .await
    }

    pub(crate) async fn notify_outbound_webhooks_preoptimized(
        &self,
        hooks: &[OutboundWebhookConfig],
        task_name: &str,
        drive_id: &str,
        optimized: &[DownstreamChangeEvent],
    ) -> Vec<String> {
        webhooks::notify_outbound_webhooks_preoptimized(self, hooks, task_name, drive_id, optimized)
            .await
    }
}
