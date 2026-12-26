use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DispatchReport {
    pub logs: Vec<String>,
    pub succeeded: usize,
    pub failed: Vec<String>,
}

impl DispatchReport {
    pub fn record_success(&mut self, msg: String) {
        self.succeeded += 1;
        self.logs.push(msg);
    }

    pub fn record_failure(&mut self, msg: String) {
        self.failed.push(msg.clone());
        self.logs.push(msg);
    }

    pub fn merge(&mut self, other: Self) {
        self.succeeded += other.succeeded;
        self.logs.extend(other.logs);
        self.failed.extend(other.failed);
    }

    pub fn has_failures(&self) -> bool {
        !self.failed.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.logs.is_empty()
    }

    pub fn into_logs(self) -> Vec<String> {
        self.logs
    }

    pub fn into_classified_logs(self) -> Vec<(bool, String)> {
        let mut failed_counts: HashMap<String, usize> = HashMap::new();
        for msg in self.failed {
            *failed_counts.entry(msg).or_insert(0) += 1;
        }
        self.logs
            .into_iter()
            .map(|msg| {
                let is_failure = if let Some(count) = failed_counts.get_mut(&msg) {
                    if *count > 0 {
                        *count -= 1;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                (is_failure, msg)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_report_is_empty_and_has_no_failures() {
        let report = DispatchReport::default();
        assert!(report.is_empty());
        assert!(!report.has_failures());
        assert_eq!(report.succeeded, 0);
        assert!(report.clone().into_logs().is_empty());
        assert!(report.into_classified_logs().is_empty());
    }

    #[test]
    fn record_success_and_failure_track_counts_and_preserve_order() {
        let mut report = DispatchReport::default();
        report.record_success("ok-1".to_string());
        report.record_failure("err-1".to_string());
        report.record_success("ok-2".to_string());

        assert!(!report.is_empty());
        assert!(report.has_failures());
        assert_eq!(report.succeeded, 2);
        assert_eq!(report.failed, vec!["err-1".to_string()]);
        assert_eq!(
            report.clone().into_logs(),
            vec!["ok-1".to_string(), "err-1".to_string(), "ok-2".to_string()]
        );
        assert_eq!(
            report.into_classified_logs(),
            vec![
                (false, "ok-1".to_string()),
                (true, "err-1".to_string()),
                (false, "ok-2".to_string()),
            ]
        );
    }

    #[test]
    fn merge_combines_counts_logs_and_failures_in_order() {
        let mut left = DispatchReport::default();
        left.record_success("left-ok".to_string());
        left.record_failure("left-err".to_string());

        let mut right = DispatchReport::default();
        right.record_failure("right-err".to_string());
        right.record_success("right-ok".to_string());

        left.merge(DispatchReport::default());
        left.merge(right);

        assert_eq!(left.succeeded, 2);
        assert_eq!(
            left.failed,
            vec!["left-err".to_string(), "right-err".to_string()]
        );
        assert_eq!(
            left.into_classified_logs(),
            vec![
                (false, "left-ok".to_string()),
                (true, "left-err".to_string()),
                (true, "right-err".to_string()),
                (false, "right-ok".to_string()),
            ]
        );
    }

    #[test]
    fn into_classified_logs_handles_duplicate_messages_across_success_and_failure() {
        let mut report = DispatchReport::default();
        report.record_failure("same-msg".to_string());
        report.record_success("same-msg".to_string());
        report.record_failure("dup-err".to_string());
        report.record_failure("dup-err".to_string());

        assert_eq!(
            report.into_classified_logs(),
            vec![
                (true, "same-msg".to_string()),
                (false, "same-msg".to_string()),
                (true, "dup-err".to_string()),
                (true, "dup-err".to_string()),
            ]
        );
    }
}
